//! Main `eframe`/`egui` application state, background event loop, virtualized gallery,
//! full-screen zoom/pan viewer, multi-select exporter, and settings view.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, FontId, Id, Key, Layout, Rect,
    RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use rp_core::format::{format_bytes, format_duration};
use rp_core::strings::EN;
use rp_core::{
    Album, AppSettings, DateRange, DeviceInfo, DeviceKind, DeviceState, DeviceTransport,
    ExportConflict, ExportProgress, ExportResult, GalleryView, IndexProgress, MediaFilter,
    MediaKind, MediaSummary, RemoteId, SortOrder, ThemeMode, ThumbPriority, ThumbState,
};
use rp_index::{run_index_scan, IndexDb, ScanOptions};
use rp_thumbs::{decode_bytes_to_rgba, CacheStats, ThumbCache, ThumbJob, ThumbPool, ThumbResult};
use rp_transport::{
    adb_available, enumerate_wpd_devices, list_adb_devices, spawn_device_monitor, AdbTransport,
    IosTransport, MockTransport, UsbDeviceChange, WpdTransport,
};
use tokio::io::AsyncReadExt;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::exporter::export_items;
use crate::grid::{GridLayout, LayoutRow, GRID_GAP, HEADER_HEIGHT};
use crate::icons::{self, Icon};
use crate::settings::save_settings;
use crate::theme::Palette;

const MAX_GPU_TEXTURES: usize = 240;

enum BackendEvent {
    Connected {
        info: DeviceInfo,
        transport: Arc<dyn DeviceTransport>,
    },
    ConnectFailed {
        state: DeviceState,
        message: String,
    },
    DeviceRemoved,
    IndexUpdate(IndexProgress),
    ThumbReady(ThumbResult),
    ViewerLoaded {
        gen: u64,
        image: Result<(u32, u32, Vec<u8>, u32, u32), String>,
    },
    VideoTempReady {
        gen: u64,
        result: Result<PathBuf, String>,
    },
    ExportUpdate(ExportProgress),
    ExportFinished(ExportResult),
}

struct ViewerState {
    index: usize,
    zoom: f32,
    pan: egui::Vec2,
    show_metadata: bool,
    gen: u64,
    full_texture: Option<TextureHandle>,
    loading_full: bool,
    load_error: Option<String>,
    video_opening: bool,
}

#[derive(Default)]
struct DragSelectState {
    active: bool,
    origin: egui::Pos2,
    current: egui::Pos2,
}

/// Top-level RustyPhotos desktop application.
pub struct RustyPhotosApp {
    base_dir: PathBuf,
    settings: AppSettings,
    palette: Palette,
    rt: Arc<Runtime>,
    db: IndexDb,
    cache: ThumbCache,
    thumb_pool: ThumbPool,
    _usb_monitor: rp_transport::monitor::DeviceMonitorHandle,

    event_rx: mpsc::UnboundedReceiver<BackendEvent>,
    event_tx: mpsc::UnboundedSender<BackendEvent>,

    active_device: Option<DeviceInfo>,
    active_transport: Option<Arc<dyn DeviceTransport>>,
    device_state: DeviceState,
    status_note: String,
    supports_favorites: bool,
    scan_cancel: Option<Arc<AtomicBool>>,
    last_progress: Option<IndexProgress>,

    view: GalleryView,
    filter_kind: Option<MediaKind>,
    date_preset: DatePreset,
    search_text: String,
    albums: Vec<Album>,
    items: Vec<MediaSummary>,
    grid_layout: GridLayout,
    layout_dirty: bool,
    last_grid_refresh: Instant,

    textures: HashMap<String, (TextureHandle, u64)>,
    tex_clock: u64,

    selected_ids: HashSet<i64>,
    last_selected_index: Option<usize>,
    focused_index: Option<usize>,
    drag_select: DragSelectState,

    viewer: Option<ViewerState>,
    viewer_gen: Arc<AtomicU64>,

    export_conflict: ExportConflict,
    export_progress: Option<ExportProgress>,
    export_cancel: Option<Arc<AtomicBool>>,
    export_banner: Option<(String, bool)>,

    cache_stats: CacheStats,
    confirm_clear_cache: bool,
    temp_video_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DatePreset {
    All,
    Last7Days,
    Last30Days,
    LastYear,
}

impl DatePreset {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All dates",
            Self::Last7Days => "Last 7 days",
            Self::Last30Days => "Last 30 days",
            Self::LastYear => "Last year",
        }
    }

    fn to_range(self) -> DateRange {
        let now = chrono::Utc::now().timestamp();
        match self {
            Self::All => DateRange::default(),
            Self::Last7Days => DateRange {
                from_ts: Some(now - 7 * 86_400),
                to_ts: None,
            },
            Self::Last30Days => DateRange {
                from_ts: Some(now - 30 * 86_400),
                to_ts: None,
            },
            Self::LastYear => DateRange {
                from_ts: Some(now - 365 * 86_400),
                to_ts: None,
            },
        }
    }
}

impl RustyPhotosApp {
    /// Construct the application, open WAL cache, restore offline library, and start USB watcher.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        base_dir: PathBuf,
        settings: AppSettings,
        rt: Arc<Runtime>,
        mock_count: Option<usize>,
    ) -> anyhow::Result<Self> {
        let palette = Palette::resolve(settings.theme);
        palette.apply(&cc.egui_ctx);

        let db = IndexDb::open(&settings.cache_dir.join("index.db"))?;
        let cache = ThumbCache::open(
            &settings.cache_dir,
            settings.max_cache_mb.saturating_mul(1024 * 1024),
        )?;
        let cache_stats = cache.stats().unwrap_or_default();

        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let (thumb_tx, mut thumb_rx) = mpsc::unbounded_channel();
        let tx_thumb_fwd = event_tx.clone();
        rt.spawn(async move {
            while let Some(res) = thumb_rx.recv().await {
                if tx_thumb_fwd.send(BackendEvent::ThumbReady(res)).is_err() {
                    break;
                }
            }
        });

        let workers = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(2, 4))
            .unwrap_or(2);
        let thumb_pool = ThumbPool::start(
            workers,
            settings.thumb_decode_edge_px,
            cache.clone(),
            db.clone(),
            rt.handle().clone(),
            thumb_tx,
        );

        let (mut usb_rx, usb_monitor) = spawn_device_monitor();
        let tx_usb = event_tx.clone();
        let prefer_adb = settings.prefer_adb;
        rt.spawn(async move {
            while let Some(change) = usb_rx.recv().await {
                match change {
                    UsbDeviceChange::Arrived(sym) => {
                        info!("USB WPD arrival: {sym}");
                        discover_and_connect(prefer_adb, tx_usb.clone()).await;
                    }
                    UsbDeviceChange::Removed(sym) => {
                        info!("USB WPD removal: {sym}");
                        let _ = tx_usb.send(BackendEvent::DeviceRemoved);
                    }
                }
            }
        });

        let mut app = Self {
            base_dir,
            settings,
            palette,
            rt,
            db,
            cache,
            thumb_pool,
            _usb_monitor: usb_monitor,
            event_rx,
            event_tx,
            active_device: None,
            active_transport: None,
            device_state: DeviceState::Disconnected,
            status_note: String::new(),
            supports_favorites: false,
            scan_cancel: None,
            last_progress: None,
            view: GalleryView::AllPhotos,
            filter_kind: None,
            date_preset: DatePreset::All,
            search_text: String::new(),
            albums: Vec::new(),
            items: Vec::new(),
            grid_layout: GridLayout::default(),
            layout_dirty: true,
            last_grid_refresh: Instant::now(),
            textures: HashMap::new(),
            tex_clock: 0,
            selected_ids: HashSet::new(),
            last_selected_index: None,
            focused_index: None,
            drag_select: DragSelectState::default(),
            viewer: None,
            viewer_gen: Arc::new(AtomicU64::new(0)),
            export_conflict: ExportConflict::Rename,
            export_progress: None,
            export_cancel: None,
            export_banner: None,
            cache_stats,
            confirm_clear_cache: false,
            temp_video_files: Vec::new(),
        };

        if let Some(count) = mock_count {
            app.start_mock_device(count);
        } else {
            // Instant offline cached startup (<2s) before touching USB.
            if let Ok(devices) = app.db.list_devices() {
                if let Some(recent) = devices.first() {
                    app.active_device = Some(DeviceInfo {
                        id: rp_core::DeviceId(recent.id.clone()),
                        name: recent.name.clone(),
                        kind: recent.kind,
                        transport_name: "cache".to_string(),
                        supports_favorites: recent.kind == DeviceKind::Mock,
                        read_only_note: EN.hint_offline_cache.to_string(),
                    });
                    app.supports_favorites = recent.kind == DeviceKind::Mock;
                    app.status_note = EN.hint_offline_cache.to_string();
                    app.reload_from_db();
                }
            }
            app.trigger_device_discovery();
        }

        Ok(app)
    }

    fn trigger_device_discovery(&mut self) {
        let tx = self.event_tx.clone();
        let prefer_adb = self.settings.prefer_adb;
        self.device_state = DeviceState::Connecting;
        self.rt.spawn(async move {
            discover_and_connect(prefer_adb, tx).await;
        });
    }

    fn start_mock_device(&mut self, count: usize) {
        let transport: Arc<dyn DeviceTransport> = Arc::new(MockTransport::synthetic(count));
        let tx = self.event_tx.clone();
        self.device_state = DeviceState::Connecting;
        self.rt.spawn(async move {
            match transport.connect().await {
                Ok(info) => {
                    let _ = tx.send(BackendEvent::Connected { info, transport });
                }
                Err(e) => {
                    let _ = tx.send(BackendEvent::ConnectFailed {
                        state: DeviceState::Error(e.to_string()),
                        message: e.to_string(),
                    });
                }
            }
        });
    }

    fn start_index_scan(&mut self, info: DeviceInfo, transport: Arc<dyn DeviceTransport>) {
        if let Some(cancel) = self.scan_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.scan_cancel = Some(Arc::clone(&cancel));
        self.device_state = DeviceState::Indexing {
            found: 0,
            thumbs_ready: self.thumb_pool.completed_count(),
        };
        self.last_progress = None;

        let db = self.db.clone();
        let event_tx = self.event_tx.clone();
        let (prog_tx, mut prog_rx) = mpsc::unbounded_channel();
        let tx_fwd = event_tx.clone();
        self.rt.spawn(async move {
            while let Some(prog) = prog_rx.recv().await {
                if tx_fwd.send(BackendEvent::IndexUpdate(prog)).is_err() {
                    break;
                }
            }
        });
        let info_clone = info.clone();
        self.rt.spawn(async move {
            if let Err(e) = run_index_scan(
                transport,
                &info_clone,
                db,
                ScanOptions { batch_size: 500 },
                cancel,
                prog_tx,
            )
            .await
            {
                warn!("Index scan failed: {e}");
                let _ = event_tx.send(BackendEvent::ConnectFailed {
                    state: DeviceState::Error(e.to_string()),
                    message: e.to_string(),
                });
            }
        });
    }

    fn active_device_id(&self) -> Option<&str> {
        self.active_device.as_ref().map(|d| d.id.0.as_str())
    }

    fn reload_from_db(&mut self) {
        let Some(device_id) = self.active_device_id().map(ToOwned::to_owned) else {
            self.items.clear();
            self.albums.clear();
            self.layout_dirty = true;
            return;
        };

        if let Ok(albums) = self.db.list_albums(&device_id) {
            self.albums = disambiguate_album_names(albums);
        }

        let filter = MediaFilter {
            kind: match self.view {
                GalleryView::AllVideos => Some(MediaKind::Video),
                _ => self.filter_kind,
            },
            album_id: match self.view {
                GalleryView::Album(id) => Some(id),
                _ => None,
            },
            favorites_only: matches!(self.view, GalleryView::Favorites),
            date_range: self.date_preset.to_range(),
            search: self.search_text.clone(),
        };

        if let Ok(rows) = self
            .db
            .query_summaries(&device_id, &filter, self.settings.sort_order)
        {
            self.items = rows;
            self.layout_dirty = true;
            self.selected_ids
                .retain(|id| self.items.iter().any(|m| m.id == *id));
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        let mut need_repaint = false;
        let mut need_db_refresh = false;

        while let Ok(ev) = self.event_rx.try_recv() {
            need_repaint = true;
            match ev {
                BackendEvent::Connected { info, transport } => {
                    self.supports_favorites = info.supports_favorites;
                    self.status_note = info.read_only_note.clone();
                    self.active_device = Some(info.clone());
                    self.active_transport = Some(Arc::clone(&transport));
                    self.thumb_pool.set_transport(Some(Arc::clone(&transport)));
                    self.reload_from_db();
                    self.start_index_scan(info, transport);
                }
                BackendEvent::ConnectFailed { state, message } => {
                    self.device_state = state;
                    self.status_note = message;
                }
                BackendEvent::DeviceRemoved => {
                    if let Some(cancel) = self.scan_cancel.take() {
                        cancel.store(true, Ordering::Relaxed);
                    }
                    self.active_transport = None;
                    self.thumb_pool.set_transport(None);
                    self.device_state = DeviceState::Disconnected;
                    self.status_note = EN.hint_offline_cache.to_string();
                }
                BackendEvent::IndexUpdate(prog) => {
                    let done = prog.done;
                    self.last_progress = Some(prog.clone());
                    if done {
                        self.device_state = DeviceState::Ready;
                        need_db_refresh = true;
                    } else if prog.aborted {
                        self.device_state = DeviceState::Disconnected;
                        need_db_refresh = true;
                    } else {
                        self.device_state = DeviceState::Indexing {
                            found: prog.found,
                            thumbs_ready: self.thumb_pool.completed_count(),
                        };
                        if self.last_grid_refresh.elapsed() >= Duration::from_millis(350) {
                            need_db_refresh = true;
                        }
                    }
                }
                BackendEvent::ThumbReady(res) => {
                    if let Some(jpeg) = res.jpeg_bytes {
                        if !self.textures.contains_key(&res.hash) {
                            if let Ok(decoded) = decode_bytes_to_rgba(
                                &jpeg,
                                None,
                                self.settings.thumb_decode_edge_px,
                            ) {
                                let img = ColorImage::from_rgba_unmultiplied(
                                    [decoded.width as usize, decoded.height as usize],
                                    &decoded.rgba,
                                );
                                self.tex_clock = self.tex_clock.saturating_add(1);
                                let handle = ctx.load_texture(
                                    format!("thumb-{}", res.hash),
                                    img,
                                    TextureOptions::LINEAR,
                                );
                                self.textures
                                    .insert(res.hash.clone(), (handle, self.tex_clock));
                                self.evict_gpu_textures();
                            }
                        }
                    }
                    if let Some(item) = self.items.iter_mut().find(|m| m.id == res.media_id) {
                        item.thumb_state = res.state;
                    }
                    if !res.from_cache {
                        self.cache_stats = self.cache.stats().unwrap_or(self.cache_stats);
                    }
                }
                BackendEvent::ViewerLoaded { gen, image } => {
                    if let Some(viewer) = self.viewer.as_mut() {
                        if viewer.gen == gen {
                            viewer.loading_full = false;
                            match image {
                                Ok((w, h, rgba, _, _)) => {
                                    let img = ColorImage::from_rgba_unmultiplied(
                                        [w as usize, h as usize],
                                        &rgba,
                                    );
                                    viewer.full_texture = Some(ctx.load_texture(
                                        format!("viewer-{gen}"),
                                        img,
                                        TextureOptions::LINEAR,
                                    ));
                                    viewer.load_error = None;
                                }
                                Err(err) => {
                                    viewer.load_error = Some(err);
                                }
                            }
                        }
                    }
                }
                BackendEvent::VideoTempReady { gen, result } => {
                    if let Some(viewer) = self.viewer.as_mut() {
                        if viewer.gen == gen {
                            viewer.video_opening = false;
                            match result {
                                Ok(path) => {
                                    open_with_system_player(&path);
                                    self.temp_video_files.push(path);
                                }
                                Err(err) => {
                                    viewer.load_error = Some(err);
                                }
                            }
                        }
                    }
                }
                BackendEvent::ExportUpdate(prog) => {
                    self.export_progress = Some(prog);
                }
                BackendEvent::ExportFinished(res) => {
                    self.export_progress = None;
                    self.export_cancel = None;
                    let summary = if res.cancelled {
                        format!(
                            "Export cancelled ({} saved, {} skipped).",
                            res.exported, res.skipped
                        )
                    } else if res.failed > 0 {
                        format!(
                            "Saved {} item(s), {} skipped, {} failed. {}",
                            res.exported,
                            res.skipped,
                            res.failed,
                            res.first_error.unwrap_or_default()
                        )
                    } else {
                        format!(
                            "Saved {} item(s) ({} skipped) to {}.",
                            res.exported,
                            res.skipped,
                            res.destination.display()
                        )
                    };
                    self.export_banner = Some((summary, res.failed > 0));
                }
            }
        }

        if need_db_refresh {
            self.last_grid_refresh = Instant::now();
            self.reload_from_db();
        }
        if need_repaint || self.export_progress.is_some() {
            ctx.request_repaint();
        }
    }

    fn evict_gpu_textures(&mut self) {
        if self.textures.len() <= MAX_GPU_TEXTURES {
            return;
        }
        let mut order: Vec<(String, u64)> = self
            .textures
            .iter()
            .map(|(k, (_, tick))| (k.clone(), *tick))
            .collect();
        order.sort_by_key(|(_, tick)| *tick);
        let remove_count = self.textures.len() - MAX_GPU_TEXTURES;
        for (key, _) in order.into_iter().take(remove_count) {
            self.textures.remove(&key);
        }
    }

    fn request_thumbnail(&self, item: &MediaSummary, priority: ThumbPriority) {
        if self.textures.contains_key(item.hash.as_ref()) {
            return;
        }
        if matches!(
            item.thumb_state,
            ThumbState::Failed | ThumbState::SkippedTooLarge
        ) {
            return;
        }
        self.thumb_pool.enqueue(ThumbJob {
            media_id: item.id,
            hash: item.hash.to_string(),
            remote_id: item.remote_id.to_string(),
            filename: item.filename.to_string(),
            kind: item.kind,
            size: item.size,
            priority,
            max_video_probe_bytes: self.settings.max_video_probe_mb.saturating_mul(1024 * 1024),
        });
    }

    fn open_viewer_at(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        let gen = self.viewer_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let item = self.items[index].clone();
        let has_transport = self.active_transport.is_some();
        self.viewer = Some(ViewerState {
            index,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            show_metadata: true,
            gen,
            full_texture: None,
            loading_full: item.kind == MediaKind::Photo && has_transport,
            load_error: if has_transport {
                None
            } else {
                Some("Device offline: showing cached thumbnail.".to_string())
            },
            video_opening: false,
        });

        if item.kind == MediaKind::Photo {
            if let Some(transport) = self.active_transport.clone() {
                let tx = self.event_tx.clone();
                let rid = RemoteId(item.remote_id.to_string());
                let filename = item.filename.to_string();
                self.rt.spawn(async move {
                    let loaded = load_full_image(transport, rid, filename).await;
                    let _ = tx.send(BackendEvent::ViewerLoaded { gen, image: loaded });
                });
            }
        }
    }

    fn start_export(&mut self) {
        let Some(transport) = self.active_transport.clone() else {
            self.export_banner = Some((
                "Connect your phone to export original files.".to_string(),
                true,
            ));
            return;
        };
        let selected: Vec<MediaSummary> = self
            .items
            .iter()
            .filter(|m| self.selected_ids.contains(&m.id))
            .cloned()
            .collect();
        if selected.is_empty() {
            return;
        }
        let Some(dest_dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };

        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(Arc::clone(&cancel));
        self.export_banner = None;
        let conflict = self.export_conflict;
        let event_tx = self.event_tx.clone();
        let (prog_tx, mut prog_rx) = mpsc::unbounded_channel();
        let tx_fwd = event_tx.clone();
        self.rt.spawn(async move {
            while let Some(prog) = prog_rx.recv().await {
                if tx_fwd.send(BackendEvent::ExportUpdate(prog)).is_err() {
                    break;
                }
            }
        });
        self.rt.spawn(async move {
            let res = export_items(transport, selected, dest_dir, conflict, cancel, prog_tx).await;
            let _ = event_tx.send(BackendEvent::ExportFinished(res));
        });
    }

    fn persist_settings(&self) {
        let _ = save_settings(&self.base_dir, &self.settings);
    }

    fn handle_global_keys(&mut self, ctx: &egui::Context) {
        if let Some(viewer) = self.viewer.as_mut() {
            let len = self.items.len();
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.viewer = None;
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) && viewer.index + 1 < len {
                let next = viewer.index + 1;
                self.open_viewer_at(next);
                return;
            }
            if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) && viewer.index > 0 {
                let prev = viewer.index - 1;
                self.open_viewer_at(prev);
                return;
            }
            return;
        }

        // Ignore shortcuts while typing in search box.
        if ctx.wants_keyboard_input() {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if !self.selected_ids.is_empty() {
                self.selected_ids.clear();
            } else if matches!(self.view, GalleryView::Album(_)) {
                self.view = GalleryView::Albums;
                self.reload_from_db();
            }
        }

        // Ctrl + scroll zooms thumbnail tile size cleanly.
        let zoom_delta = ctx.input(|i| {
            if i.modifiers.ctrl {
                i.raw_scroll_delta.y
            } else {
                0.0
            }
        });
        if zoom_delta.abs() > 0.1 {
            let next = (self.settings.thumb_size_px + zoom_delta * 0.25).clamp(84.0, 300.0);
            if (next - self.settings.thumb_size_px).abs() >= 1.0 {
                self.settings.thumb_size_px = next;
                self.layout_dirty = true;
            }
        }

        let cols = self.grid_layout.columns.max(1);
        if !self.items.is_empty()
            && !matches!(self.view, GalleryView::Albums | GalleryView::Settings)
        {
            if ctx.input(|i| i.key_pressed(Key::ArrowRight)) {
                let cur = self.focused_index.unwrap_or(0);
                self.focused_index = Some((cur + 1).min(self.items.len() - 1));
            } else if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) {
                let cur = self.focused_index.unwrap_or(0);
                self.focused_index = Some(cur.saturating_sub(1));
            } else if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
                let cur = self.focused_index.unwrap_or(0);
                self.focused_index = Some((cur + cols).min(self.items.len() - 1));
            } else if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
                let cur = self.focused_index.unwrap_or(0);
                self.focused_index = Some(cur.saturating_sub(cols));
            } else if ctx.input(|i| i.key_pressed(Key::Enter)) {
                if let Some(idx) = self.focused_index {
                    self.open_viewer_at(idx);
                }
            }
        }
    }

    fn render_sidebar(&mut self, ctx: &egui::Context) {
        let pal = self.palette;
        egui::SidePanel::left("rp_sidebar")
            .exact_width(216.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_sidebar)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(egui::Margin::symmetric(12, 14)),
            )
            .show(ctx, |ui| {
                // Brand title
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Photos, pal.accent);
                    ui.label(
                        RichText::new(EN.app_name)
                            .size(17.0)
                            .strong()
                            .color(pal.text_primary),
                    );
                });
                ui.add_space(16.0);

                if self.sidebar_row(
                    ui,
                    Icon::Photos,
                    EN.nav_all_photos,
                    matches!(self.view, GalleryView::AllPhotos),
                    None,
                ) {
                    self.view = GalleryView::AllPhotos;
                    self.filter_kind = None;
                    self.reload_from_db();
                }
                if self.sidebar_row(
                    ui,
                    Icon::Video,
                    EN.nav_all_videos,
                    matches!(self.view, GalleryView::AllVideos),
                    None,
                ) {
                    self.view = GalleryView::AllVideos;
                    self.filter_kind = Some(MediaKind::Video);
                    self.reload_from_db();
                }
                if self.supports_favorites
                    && self.sidebar_row(
                        ui,
                        Icon::Star,
                        EN.nav_favorites,
                        matches!(self.view, GalleryView::Favorites),
                        None,
                    )
                {
                    self.view = GalleryView::Favorites;
                    self.filter_kind = None;
                    self.reload_from_db();
                }
                if self.sidebar_row(
                    ui,
                    Icon::Folder,
                    EN.nav_albums,
                    matches!(self.view, GalleryView::Albums),
                    Some(self.albums.len()),
                ) {
                    self.view = GalleryView::Albums;
                    self.filter_kind = None;
                    self.reload_from_db();
                }

                if !self.albums.is_empty() {
                    ui.add_space(14.0);
                    ui.label(RichText::new("FOLDERS").size(10.5).color(pal.text_muted));
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .id_salt("sidebar_albums")
                        .max_height(ui.available_height() - 108.0)
                        .show(ui, |ui| {
                            let snapshot = self.albums.clone();
                            for album in snapshot.iter().take(24) {
                                let active = self.view == GalleryView::Album(album.id);
                                if self.sidebar_row(
                                    ui,
                                    Icon::Folder,
                                    &album.name,
                                    active,
                                    Some(album.item_count as usize),
                                ) {
                                    self.view = GalleryView::Album(album.id);
                                    self.filter_kind = None;
                                    self.reload_from_db();
                                }
                            }
                        });
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        icons::paint(ui.painter(), rect, Icon::Shield, pal.success);
                        ui.label(
                            RichText::new("Read-only USB")
                                .size(11.5)
                                .color(pal.text_secondary),
                        );
                    });
                    ui.add_space(6.0);
                    if self.sidebar_row(
                        ui,
                        Icon::Settings,
                        EN.nav_settings,
                        matches!(self.view, GalleryView::Settings),
                        None,
                    ) {
                        self.view = GalleryView::Settings;
                        self.cache_stats = self.cache.stats().unwrap_or(self.cache_stats);
                    }
                    ui.separator();
                });
            });
    }

    fn sidebar_row(
        &self,
        ui: &mut Ui,
        icon: Icon,
        label: &str,
        active: bool,
        count: Option<usize>,
    ) -> bool {
        let pal = self.palette;
        let desired = vec2(ui.available_width(), 30.0);
        let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
        let bg = if active {
            pal.bg_selected
        } else if resp.hovered() {
            pal.bg_hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, pal.accent),
                egui::StrokeKind::Inside,
            );
        }
        let icon_rect =
            Rect::from_center_size(pos2(rect.left() + 15.0, rect.center().y), vec2(15.0, 15.0));
        let fg = if active {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        icons::paint(ui.painter(), icon_rect, icon, fg);
        ui.painter().text(
            pos2(rect.left() + 30.0, rect.center().y),
            Align2::LEFT_CENTER,
            truncate_label(label, 18),
            FontId::proportional(13.0),
            fg,
        );
        if let Some(n) = count {
            ui.painter().text(
                pos2(rect.right() - 8.0, rect.center().y),
                Align2::RIGHT_CENTER,
                n.to_string(),
                FontId::proportional(11.0),
                pal.text_muted,
            );
        }
        resp.clicked()
    }

    fn render_topbar(&mut self, ctx: &egui::Context) {
        let pal = self.palette;
        egui::TopBottomPanel::top("rp_topbar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_surface)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(egui::Margin::symmetric(16, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    // Device status pill
                    let (status_text, status_color, icon) = match &self.device_state {
                        DeviceState::Disconnected => (EN.state_disconnected.to_string(), pal.text_muted, Icon::Usb),
                        DeviceState::Connecting => (EN.state_connecting.to_string(), pal.warning, Icon::Usb),
                        DeviceState::Locked => (EN.state_locked.to_string(), pal.warning, Icon::Lock),
                        DeviceState::NotTrusted => (EN.state_not_trusted.to_string(), pal.warning, Icon::Lock),
                        DeviceState::Ready => {
                            let name = self.active_device.as_ref().map(|d| d.name.as_str()).unwrap_or("Phone");
                            (format!("{name} | {}", EN.state_ready), pal.success, Icon::Shield)
                        }
                        DeviceState::Indexing { found, thumbs_ready } => (
                            format!("Indexing {found} found, {thumbs_ready} thumbs"),
                            pal.accent,
                            Icon::Refresh,
                        ),
                        DeviceState::Error(_) => (EN.state_error.to_string(), pal.destructive, Icon::Warning),
                    };

                    egui::Frame::NONE
                        .fill(pal.bg_elevated)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(13.0, 13.0), Sense::hover());
                                icons::paint(ui.painter(), r, icon, status_color);
                                ui.label(RichText::new(status_text).size(12.0).color(pal.text_primary));
                            });
                        });

                    if ui.button(EN.action_rescan).clicked() {
                        if let (Some(info), Some(tr)) = (self.active_device.clone(), self.active_transport.clone()) {
                            self.start_index_scan(info, tr);
                        } else {
                            self.trigger_device_discovery();
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Thumbnail size slider
                        let mut size = self.settings.thumb_size_px;
                        if ui
                            .add(egui::Slider::new(&mut size, 84.0..=280.0).show_value(false))
                            .changed()
                        {
                            self.settings.thumb_size_px = size;
                            self.layout_dirty = true;
                        }
                        ui.label(RichText::new("Size").size(11.5).color(pal.text_muted));

                        // Sort button
                        let sort_label = match self.settings.sort_order {
                            SortOrder::NewestFirst => EN.label_newest,
                            SortOrder::OldestFirst => EN.label_oldest,
                        };
                        if ui.button(sort_label).clicked() {
                            self.settings.sort_order = match self.settings.sort_order {
                                SortOrder::NewestFirst => SortOrder::OldestFirst,
                                SortOrder::OldestFirst => SortOrder::NewestFirst,
                            };
                            self.persist_settings();
                            self.reload_from_db();
                        }

                        // Custom date range menu (never native select)
                        egui::menu::menu_button(ui, self.date_preset.label(), |ui| {
                            for preset in [
                                DatePreset::All,
                                DatePreset::Last7Days,
                                DatePreset::Last30Days,
                                DatePreset::LastYear,
                            ] {
                                if ui
                                    .selectable_label(self.date_preset == preset, preset.label())
                                    .clicked()
                                {
                                    self.date_preset = preset;
                                    self.reload_from_db();
                                    ui.close_menu();
                                }
                            }
                        });

                        // Search box
                        let search_resp = ui.add(
                            egui::TextEdit::singleline(&mut self.search_text)
                                .desired_width(180.0)
                                .hint_text(EN.label_search),
                        );
                        if search_resp.changed() {
                            self.reload_from_db();
                        }
                    });
                });

                // Export / multi-select action strip
                if !self.selected_ids.is_empty() || self.export_progress.is_some() || self.export_banner.is_some() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if let Some(prog) = self.export_progress.clone() {
                            let frac = if prog.total == 0 {
                                0.0
                            } else {
                                prog.completed as f32 / prog.total as f32
                            };
                            ui.add(egui::ProgressBar::new(frac).desired_width(220.0).text(format!(
                                "Saving {}/{} ({})",
                                prog.completed,
                                prog.total,
                                format_bytes(prog.bytes_copied)
                            )));
                            if ui.button(EN.action_cancel).clicked() {
                                if let Some(cancel) = self.export_cancel.as_ref() {
                                    cancel.store(true, Ordering::Relaxed);
                                }
                            }
                        } else if !self.selected_ids.is_empty() {
                            ui.label(
                                RichText::new(format!("{} selected", self.selected_ids.len()))
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            egui::menu::menu_button(
                                ui,
                                match self.export_conflict {
                                    ExportConflict::Skip => "If exists: Skip",
                                    ExportConflict::Rename => "If exists: Rename",
                                    ExportConflict::Overwrite => "If exists: Overwrite",
                                },
                                |ui| {
                                    for (c, lbl) in [
                                        (ExportConflict::Rename, "Rename"),
                                        (ExportConflict::Skip, "Skip"),
                                        (ExportConflict::Overwrite, "Overwrite"),
                                    ] {
                                        if ui.selectable_label(self.export_conflict == c, lbl).clicked() {
                                            self.export_conflict = c;
                                            ui.close_menu();
                                        }
                                    }
                                },
                            );
                            let (dl_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                            icons::paint(ui.painter(), dl_r, Icon::Download, pal.accent);
                            let btn = egui::Button::new(
                                RichText::new(EN.action_export).color(pal.accent_text),
                            )
                            .fill(pal.accent);
                            if ui.add(btn).clicked() {
                                self.start_export();
                            }
                            if ui.button("Clear selection").clicked() {
                                self.selected_ids.clear();
                            }
                        } else if let Some((msg, is_err)) = self.export_banner.clone() {
                            let color = if is_err { pal.destructive } else { pal.success };
                            ui.label(RichText::new(msg).color(color));
                            if ui.button("Dismiss").clicked() {
                                self.export_banner = None;
                            }
                        }
                    });
                }

                // Indexing progress bar (non-blocking: gallery remains usable underneath)
                if let DeviceState::Indexing { .. } = self.device_state {
                    if let Some(p) = &self.last_progress {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new(format!(
                                    "Scanning device: {} found ({} new, {} albums, {:.0} items/s). You can browse while indexing continues.",
                                    p.found, p.added, p.albums, p.items_per_sec
                                ))
                                .size(11.5)
                                .color(pal.text_secondary),
                            );
                        });
                    }
                }
            });
    }

    fn render_albums_view(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        if self.albums.is_empty() {
            self.render_empty_state(ui);
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Albums & folders")
                    .size(26.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.add_space(12.0);
            let card_w = 196.0;
            let gap = 14.0;
            let avail_w = ui.available_width().max(card_w);
            let cols = (((avail_w + gap) / (card_w + gap)).floor() as usize).max(1);
            let albums = self.albums.clone();

            egui::Grid::new("albums_grid")
                .spacing(vec2(gap, gap))
                .show(ui, |ui| {
                    for (i, album) in albums.iter().enumerate() {
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(card_w, card_w + 46.0), Sense::click());
                        let bg = if resp.hovered() {
                            pal.bg_hover
                        } else {
                            pal.bg_surface
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(10),
                            Stroke::new(
                                1.0_f32,
                                if resp.hovered() {
                                    pal.accent
                                } else {
                                    pal.border
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );

                        let img_rect =
                            Rect::from_min_size(rect.min, vec2(card_w, card_w - 18.0)).shrink(6.0);
                        ui.painter()
                            .rect_filled(img_rect, CornerRadius::same(6), pal.placeholder);

                        if let Some(hash) = &album.cover_hash {
                            if let Some((tex, tick)) = self.textures.get_mut(hash) {
                                self.tex_clock = self.tex_clock.saturating_add(1);
                                *tick = self.tex_clock;
                                paint_image_cover(
                                    ui.painter(),
                                    img_rect,
                                    tex.id(),
                                    tex.size_vec2(),
                                    6.0,
                                );
                            } else if let Some(cover_id) = album.cover_media_id {
                                if let Some(m) = self.items.iter().find(|x| x.id == cover_id) {
                                    self.request_thumbnail(m, ThumbPriority::Visible);
                                }
                                let icon_r =
                                    Rect::from_center_size(img_rect.center(), vec2(32.0, 32.0));
                                icons::paint(ui.painter(), icon_r, Icon::Folder, pal.text_muted);
                            }
                        }

                        ui.painter().text(
                            pos2(rect.left() + 12.0, img_rect.bottom() + 18.0),
                            Align2::LEFT_CENTER,
                            truncate_label(&album.name, 20),
                            FontId::proportional(14.0),
                            pal.text_primary,
                        );
                        ui.painter().text(
                            pos2(rect.left() + 12.0, img_rect.bottom() + 38.0),
                            Align2::LEFT_CENTER,
                            format!("{} items", album.item_count),
                            FontId::proportional(11.5),
                            pal.text_secondary,
                        );

                        if resp.clicked() {
                            self.view = GalleryView::Album(album.id);
                            self.filter_kind = None;
                            self.reload_from_db();
                        }
                        if (i + 1) % cols == 0 {
                            ui.end_row();
                        }
                    }
                });
        });
    }

    fn render_gallery_grid(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        if self.items.is_empty() {
            self.render_empty_state(ui);
            return;
        }

        // Heading & quick counts
        let title = match self.view {
            GalleryView::AllPhotos => EN.nav_all_photos.to_string(),
            GalleryView::AllVideos => EN.nav_all_videos.to_string(),
            GalleryView::Favorites => EN.nav_favorites.to_string(),
            GalleryView::Album(id) => self
                .albums
                .iter()
                .find(|a| a.id == id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| "Album".to_string()),
            _ => String::new(),
        };

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title)
                    .size(26.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!("{} items", self.items.len()))
                    .size(13.0)
                    .color(pal.text_muted),
            );
            if matches!(self.view, GalleryView::AllPhotos | GalleryView::Album(_)) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (kind, lbl) in [
                        (Some(MediaKind::Video), "Videos"),
                        (Some(MediaKind::Photo), "Photos"),
                        (None, "All"),
                    ] {
                        let active = self.filter_kind == kind;
                        if ui.selectable_label(active, lbl).clicked() {
                            self.filter_kind = kind;
                            self.reload_from_db();
                        }
                    }
                });
            }
        });
        ui.add_space(8.0);

        let avail_w = (ui.available_width() - 14.0).max(160.0);
        if self.layout_dirty
            || (avail_w - self.grid_layout.cached_width).abs() > 2.0
            || self.grid_layout.cached_count != self.items.len()
        {
            self.grid_layout
                .rebuild(&self.items, avail_w, self.settings.thumb_size_px);
            self.layout_dirty = false;
        }

        let mut clicked_action: Option<(usize, bool, bool, bool)> = None;
        let mut to_enqueue: Vec<(MediaSummary, ThumbPriority)> = Vec::new();
        let mut tile_rects: Vec<(usize, Rect)> = Vec::new();

        ScrollArea::vertical()
            .id_salt("main_gallery_scroll")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (origin_rect, bg_resp) = ui.allocate_exact_size(
                    vec2(avail_w, self.grid_layout.total_height),
                    Sense::click_and_drag(),
                );
                let origin = origin_rect.min;

                // Track marquee drag selection in gallery coordinate space.
                if bg_resp.drag_started() {
                    if let Some(pos) = bg_resp.interact_pointer_pos() {
                        self.drag_select.active = true;
                        self.drag_select.origin = pos;
                        self.drag_select.current = pos;
                    }
                } else if bg_resp.dragged() && self.drag_select.active {
                    if let Some(pos) = bg_resp.interact_pointer_pos() {
                        self.drag_select.current = pos;
                    }
                }

                let vis_rows =
                    self.grid_layout
                        .visible_row_range(viewport.top(), viewport.height(), 1);
                let tile_sz = self.grid_layout.tile_size;

                for row_idx in vis_rows {
                    let row = &self.grid_layout.rows[row_idx];
                    match row {
                        LayoutRow::Header {
                            label,
                            count,
                            y,
                            height,
                        } => {
                            let y_pos = origin.y + *y;
                            ui.painter().text(
                                pos2(origin.x + 2.0, y_pos + HEADER_HEIGHT * 0.56),
                                Align2::LEFT_CENTER,
                                format!("{label}  ({count})"),
                                FontId::proportional(14.5),
                                pal.text_primary,
                            );
                            let _ = height;
                        }
                        LayoutRow::Items { range, y, .. } => {
                            let is_margin = *y + tile_sz < viewport.top() || *y > viewport.bottom();
                            let prio = if is_margin {
                                ThumbPriority::Prefetch
                            } else {
                                ThumbPriority::Visible
                            };

                            for (col_idx, item_idx) in range.clone().enumerate() {
                                let item = &self.items[item_idx];
                                let tx = origin.x + (col_idx as f32) * (tile_sz + GRID_GAP);
                                let ty = origin.y + *y;
                                let rect =
                                    Rect::from_min_size(pos2(tx, ty), vec2(tile_sz, tile_sz));
                                tile_rects.push((item_idx, rect));

                                let id = Id::new(("tile", item.id));
                                let resp = ui.interact(rect, id, Sense::click());
                                let is_sel = self.selected_ids.contains(&item.id);
                                let is_focus = self.focused_index == Some(item_idx);

                                // Placeholder background
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    pal.placeholder,
                                );

                                // Thumbnail texture or queue request
                                if let Some((tex, tick)) = self.textures.get_mut(item.hash.as_ref())
                                {
                                    self.tex_clock = self.tex_clock.saturating_add(1);
                                    *tick = self.tex_clock;
                                    paint_image_cover(
                                        ui.painter(),
                                        rect,
                                        tex.id(),
                                        tex.size_vec2(),
                                        4.0,
                                    );
                                } else {
                                    to_enqueue.push((item.clone(), prio));
                                    let icon = match item.kind {
                                        MediaKind::Photo => Icon::Photos,
                                        MediaKind::Video => Icon::Video,
                                    };
                                    let icon_r = Rect::from_center_size(
                                        rect.center(),
                                        vec2(
                                            (tile_sz * 0.24).clamp(16.0, 28.0),
                                            (tile_sz * 0.24).clamp(16.0, 28.0),
                                        ),
                                    );
                                    icons::paint(ui.painter(), icon_r, icon, pal.text_muted);
                                }

                                // Video poster duration badge
                                if item.kind == MediaKind::Video {
                                    let badge_text = if item.duration_ms > 0 {
                                        format_duration(item.duration_ms)
                                    } else {
                                        "VIDEO".to_string()
                                    };
                                    let badge_rect = Rect::from_min_size(
                                        pos2(rect.right() - 56.0, rect.bottom() - 22.0),
                                        vec2(51.0, 17.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_rect,
                                        CornerRadius::same(4),
                                        Color32::from_rgba_unmultiplied(12, 14, 18, 195),
                                    );
                                    let play_r = Rect::from_center_size(
                                        pos2(badge_rect.left() + 9.0, badge_rect.center().y),
                                        vec2(9.0, 9.0),
                                    );
                                    icons::paint(ui.painter(), play_r, Icon::Play, Color32::WHITE);
                                    ui.painter().text(
                                        pos2(badge_rect.right() - 4.0, badge_rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        badge_text,
                                        FontId::proportional(10.0),
                                        Color32::WHITE,
                                    );
                                }

                                // Selection or focus frame
                                if is_sel {
                                    ui.painter().rect_filled(
                                        rect,
                                        CornerRadius::same(4),
                                        Color32::from_rgba_unmultiplied(79, 142, 247, 46),
                                    );
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(4),
                                        Stroke::new(2.0_f32, pal.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                    let chk = Rect::from_center_size(
                                        pos2(rect.left() + 14.0, rect.top() + 14.0),
                                        vec2(18.0, 18.0),
                                    );
                                    ui.painter().circle_filled(chk.center(), 9.0, pal.accent);
                                    icons::paint(
                                        ui.painter(),
                                        chk.shrink(3.0),
                                        Icon::Check,
                                        pal.accent_text,
                                    );
                                } else if is_focus || resp.hovered() {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(4),
                                        Stroke::new(
                                            if is_focus { 2.0_f32 } else { 1.0_f32 },
                                            if is_focus {
                                                pal.accent
                                            } else {
                                                pal.text_secondary
                                            },
                                        ),
                                        egui::StrokeKind::Inside,
                                    );
                                }

                                if resp.clicked() {
                                    let mods = ui.input(|i| i.modifiers);
                                    clicked_action = Some((
                                        item_idx,
                                        mods.ctrl,
                                        mods.shift,
                                        resp.double_clicked(),
                                    ));
                                }
                            }
                        }
                    }
                }

                // Draw drag-select marquee box
                if self.drag_select.active {
                    let marquee =
                        Rect::from_two_pos(self.drag_select.origin, self.drag_select.current);
                    ui.painter().rect_filled(
                        marquee,
                        CornerRadius::same(2),
                        Color32::from_rgba_unmultiplied(79, 142, 247, 36),
                    );
                    ui.painter().rect_stroke(
                        marquee,
                        CornerRadius::same(2),
                        Stroke::new(1.0_f32, pal.accent),
                        egui::StrokeKind::Inside,
                    );
                    if bg_resp.drag_stopped() {
                        for (idx, r) in &tile_rects {
                            if marquee.intersects(*r) {
                                self.selected_ids.insert(self.items[*idx].id);
                            }
                        }
                        self.drag_select.active = false;
                    }
                }
            });

        for (item, prio) in to_enqueue {
            self.request_thumbnail(&item, prio);
        }

        if let Some((idx, ctrl, shift, _dbl)) = clicked_action {
            let id = self.items[idx].id;
            self.focused_index = Some(idx);
            if shift {
                let anchor = self.last_selected_index.unwrap_or(idx);
                let (lo, hi) = if anchor <= idx {
                    (anchor, idx)
                } else {
                    (idx, anchor)
                };
                for item in &self.items[lo..=hi] {
                    self.selected_ids.insert(item.id);
                }
                self.last_selected_index = Some(idx);
            } else if ctrl {
                if !self.selected_ids.remove(&id) {
                    self.selected_ids.insert(id);
                }
                self.last_selected_index = Some(idx);
            } else {
                self.last_selected_index = Some(idx);
                self.open_viewer_at(idx);
            }
        }
    }

    fn render_empty_state(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                let (icon_rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                let (icon, heading, body) = match &self.device_state {
                    DeviceState::Locked => (Icon::Lock, EN.state_locked, EN.hint_unlock),
                    DeviceState::NotTrusted => {
                        (Icon::Lock, EN.state_not_trusted, EN.hint_iphone_trust)
                    }
                    DeviceState::Error(_) => {
                        (Icon::Warning, EN.state_error, self.status_note.as_str())
                    }
                    _ if !self.search_text.is_empty() => (
                        Icon::Search,
                        "No matching items",
                        "Try clearing your search or changing the active date filter.",
                    ),
                    _ => (Icon::Usb, EN.state_disconnected, EN.hint_android_usb),
                };
                icons::paint(ui.painter(), icon_rect, icon, pal.text_muted);
                ui.add_space(12.0);
                ui.label(
                    RichText::new(heading)
                        .size(22.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add_space(8.0);
                ui.label(RichText::new(body).size(13.5).color(pal.text_secondary));
                if matches!(
                    self.device_state,
                    DeviceState::Disconnected | DeviceState::Error(_)
                ) {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(EN.hint_iphone_trust)
                            .size(12.5)
                            .color(pal.text_muted),
                    );
                }
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    if ui.button(EN.action_rescan).clicked() {
                        self.trigger_device_discovery();
                    }
                    let demo_btn = egui::Button::new(
                        RichText::new(EN.action_demo_mode).color(pal.accent_text),
                    )
                    .fill(pal.accent);
                    if ui.add(demo_btn).clicked() {
                        self.start_mock_device(1200);
                    }
                });
                ui.add_space(16.0);
                ui.label(
                    RichText::new(EN.label_read_only)
                        .size(11.5)
                        .color(pal.text_muted),
                );
            });
        });
    }

    fn render_settings_view(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        let mut theme_changed = false;

        ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Settings")
                    .size(26.0)
                    .strong()
                    .color(pal.text_primary),
            );
            ui.add_space(16.0);

            egui::Frame::NONE
                .fill(pal.bg_surface)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(18))
                .show(ui, |ui| {
                    ui.set_max_width(640.0);
                    ui.label(RichText::new("Appearance").strong().size(15.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        for (mode, lbl) in [
                            (ThemeMode::Dark, "Dark"),
                            (ThemeMode::Light, "Light"),
                            (ThemeMode::System, "System"),
                        ] {
                            if ui
                                .selectable_label(self.settings.theme == mode, lbl)
                                .clicked()
                            {
                                self.settings.theme = mode;
                                theme_changed = true;
                            }
                        }
                    });

                    ui.add_space(16.0);
                    ui.separator();
                    ui.add_space(12.0);
                    ui.label(RichText::new("Library & Cache").strong().size(15.0));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!(
                            "Cache location: {}",
                            self.settings.cache_dir.display()
                        ))
                        .color(pal.text_secondary),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Change cache folder").clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                self.settings.cache_dir = dir;
                                self.persist_settings();
                            }
                        }
                        if ui.button("Clear cache").clicked() {
                            self.confirm_clear_cache = true;
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "Used: {} across {} thumbnail files (cap: {} MB)",
                            format_bytes(self.cache_stats.total_bytes),
                            self.cache_stats.files,
                            self.settings.max_cache_mb
                        ))
                        .size(12.0)
                        .color(pal.text_muted),
                    );

                    ui.add_space(10.0);
                    let mut cap = self.settings.max_cache_mb;
                    if ui
                        .add(egui::Slider::new(&mut cap, 128..=8192).text("Max cache (MB)"))
                        .changed()
                    {
                        self.settings.max_cache_mb = cap;
                        let _ = self.cache.set_max_bytes(cap.saturating_mul(1024 * 1024));
                        self.cache_stats = self.cache.stats().unwrap_or(self.cache_stats);
                        self.persist_settings();
                    }

                    let mut sz = self.settings.thumb_size_px;
                    if ui
                        .add(
                            egui::Slider::new(&mut sz, 84.0..=280.0)
                                .text("Default thumbnail size (px)"),
                        )
                        .changed()
                    {
                        self.settings.thumb_size_px = sz;
                        self.layout_dirty = true;
                        self.persist_settings();
                    }

                    let mut probe = self.settings.max_video_probe_mb;
                    if ui
                        .add(
                            egui::Slider::new(&mut probe, 20..=500)
                                .text("Max video poster probe (MB)"),
                        )
                        .changed()
                    {
                        self.settings.max_video_probe_mb = probe;
                        self.persist_settings();
                    }

                    ui.add_space(14.0);
                    ui.separator();
                    ui.add_space(12.0);
                    ui.label(RichText::new("Device Connection").strong().size(15.0));
                    ui.add_space(6.0);
                    let mut prefer_adb = self.settings.prefer_adb;
                    let adb_note = if adb_available() {
                        "Prefer ADB over WPD when USB debugging is authorized (adb found)"
                    } else {
                        "Prefer ADB over WPD when available (adb not found on PATH)"
                    };
                    if ui.checkbox(&mut prefer_adb, adb_note).changed() {
                        self.settings.prefer_adb = prefer_adb;
                        self.persist_settings();
                    }
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(EN.label_read_only)
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                });

            if self.confirm_clear_cache {
                ui.add_space(12.0);
                egui::Frame::NONE
                    .fill(pal.bg_surface)
                    .stroke(Stroke::new(1.0_f32, pal.destructive))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.label(
                            "Delete all cached thumbnails from disk? Your phone is never touched.",
                        );
                        ui.horizontal(|ui| {
                            let del_btn = egui::Button::new(
                                RichText::new("Delete cached thumbnails").color(Color32::WHITE),
                            )
                            .fill(pal.destructive);
                            if ui.add(del_btn).clicked() {
                                let _ = self.cache.clear();
                                let _ = self.db.reset_all_thumb_states();
                                self.textures.clear();
                                self.cache_stats = self.cache.stats().unwrap_or_default();
                                self.confirm_clear_cache = false;
                                self.reload_from_db();
                            }
                            if ui.button("Cancel").clicked() {
                                self.confirm_clear_cache = false;
                            }
                        });
                    });
            }
        });

        if theme_changed {
            self.palette = Palette::resolve(self.settings.theme);
            self.palette.apply(ui.ctx());
            self.persist_settings();
        }
    }

    fn render_viewer_overlay(&mut self, ctx: &egui::Context) {
        let Some(viewer_idx) = self.viewer.as_ref().map(|v| v.index) else {
            return;
        };
        if viewer_idx >= self.items.len() {
            self.viewer = None;
            return;
        }
        let item = self.items[viewer_idx].clone();
        let album_name = self
            .albums
            .iter()
            .find(|a| a.id == item.album_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Root".to_string());
        let pal = self.palette;

        let mut close = false;
        let mut go_prev = false;
        let mut go_next = false;
        let mut trigger_video = false;

        egui::Area::new(Id::new("rp_viewer_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter().rect_filled(screen, 0.0, pal.scrim);

                let viewer = self.viewer.as_mut().expect("viewer checked");
                let meta_w = if viewer.show_metadata { 280.0 } else { 0.0 };
                let top_h = 52.0;

                // Top viewer toolbar
                let top_rect = Rect::from_min_size(screen.min, vec2(screen.width(), top_h));
                ui.painter().rect_filled(
                    top_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(15, 18, 24, 220),
                );
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(top_rect.shrink2(vec2(16.0, 8.0))),
                    |ui| {
                        ui.horizontal(|ui| {
                            let (cl_r, cl_resp) =
                                ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                            icons::paint(
                                ui.painter(),
                                cl_r.shrink(3.0),
                                Icon::Close,
                                Color32::WHITE,
                            );
                            if cl_resp.clicked() || ui.button("Close (Esc)").clicked() {
                                close = true;
                            }
                            ui.label(
                                RichText::new(item.filename.as_ref())
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    viewer.index + 1,
                                    self.items.len()
                                ))
                                .size(12.0)
                                .color(Color32::from_rgb(180, 188, 202)),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(if viewer.show_metadata {
                                        "Hide info"
                                    } else {
                                        "Info"
                                    })
                                    .clicked()
                                {
                                    viewer.show_metadata = !viewer.show_metadata;
                                }
                                if item.kind == MediaKind::Photo {
                                    if ui.button("100%").clicked() {
                                        viewer.zoom = 1.0;
                                        viewer.pan = egui::Vec2::ZERO;
                                    }
                                    if ui.button("+").clicked() {
                                        viewer.zoom = (viewer.zoom * 1.25).clamp(0.5, 8.0);
                                    }
                                    ui.label(
                                        RichText::new(format!("{:.0}%", viewer.zoom * 100.0))
                                            .color(Color32::WHITE),
                                    );
                                    if ui.button("-").clicked() {
                                        viewer.zoom = (viewer.zoom / 1.25).clamp(0.5, 8.0);
                                    }
                                }
                            });
                        });
                    },
                );

                // Main canvas
                let canvas_rect = Rect::from_min_max(
                    pos2(screen.left(), screen.top() + top_h),
                    pos2(screen.right() - meta_w, screen.bottom()),
                );
                let canvas_resp = ui.interact(
                    canvas_rect,
                    Id::new("viewer_canvas"),
                    Sense::click_and_drag(),
                );
                let scroll_y = ui.input(|i| i.raw_scroll_delta.y);
                if canvas_resp.hovered() && scroll_y.abs() > 0.1 {
                    let factor = if scroll_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
                    viewer.zoom = (viewer.zoom * factor).clamp(0.5, 8.0);
                }
                if canvas_resp.dragged() && viewer.zoom > 1.01 {
                    viewer.pan += canvas_resp.drag_delta();
                }
                if canvas_resp.double_clicked() {
                    if viewer.zoom > 1.1 {
                        viewer.zoom = 1.0;
                        viewer.pan = egui::Vec2::ZERO;
                    } else {
                        viewer.zoom = 2.0;
                    }
                }

                // Choose full texture first, else instant thumbnail texture
                let tex = viewer
                    .full_texture
                    .as_ref()
                    .or_else(|| self.textures.get(item.hash.as_ref()).map(|(t, _)| t));
                if let Some(t) = tex {
                    let natural = t.size_vec2();
                    let fit_scale = ((canvas_rect.width() - 96.0) / natural.x.max(1.0))
                        .min((canvas_rect.height() - 48.0) / natural.y.max(1.0))
                        .max(0.05);
                    let draw_size = natural * fit_scale * viewer.zoom;
                    let draw_rect =
                        Rect::from_center_size(canvas_rect.center() + viewer.pan, draw_size);
                    ui.painter().with_clip_rect(canvas_rect).image(
                        t.id(),
                        draw_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                if item.kind == MediaKind::Video {
                    let btn_rect = Rect::from_center_size(canvas_rect.center(), vec2(220.0, 44.0));
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btn_rect), |ui| {
                        let label = if viewer.video_opening {
                            "Preparing video..."
                        } else {
                            EN.action_open_video
                        };
                        let btn = egui::Button::new(RichText::new(label).color(pal.accent_text))
                            .fill(pal.accent)
                            .min_size(vec2(220.0, 40.0));
                        if ui
                            .add_enabled(
                                !viewer.video_opening && self.active_transport.is_some(),
                                btn,
                            )
                            .clicked()
                        {
                            trigger_video = true;
                        }
                    });
                }

                // Prev / Next arrows
                if viewer.index > 0 {
                    let prev_r = Rect::from_center_size(
                        pos2(canvas_rect.left() + 30.0, canvas_rect.center().y),
                        vec2(40.0, 56.0),
                    );
                    let resp = ui.interact(prev_r, Id::new("viewer_prev"), Sense::click());
                    ui.painter().rect_filled(
                        prev_r,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(15, 18, 24, 170),
                    );
                    icons::paint(
                        ui.painter(),
                        prev_r.shrink(10.0),
                        Icon::ChevronLeft,
                        Color32::WHITE,
                    );
                    if resp.clicked() {
                        go_prev = true;
                    }
                }
                if viewer.index + 1 < self.items.len() {
                    let next_r = Rect::from_center_size(
                        pos2(canvas_rect.right() - 30.0, canvas_rect.center().y),
                        vec2(40.0, 56.0),
                    );
                    let resp = ui.interact(next_r, Id::new("viewer_next"), Sense::click());
                    ui.painter().rect_filled(
                        next_r,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(15, 18, 24, 170),
                    );
                    icons::paint(
                        ui.painter(),
                        next_r.shrink(10.0),
                        Icon::ChevronRight,
                        Color32::WHITE,
                    );
                    if resp.clicked() {
                        go_next = true;
                    }
                }

                // Metadata side drawer
                if viewer.show_metadata {
                    let meta_rect = Rect::from_min_max(
                        pos2(screen.right() - meta_w, screen.top() + top_h),
                        screen.max,
                    );
                    ui.painter().rect_filled(meta_rect, 0.0, pal.bg_surface);
                    ui.painter().rect_stroke(
                        meta_rect,
                        0.0,
                        Stroke::new(1.0_f32, pal.border),
                        egui::StrokeKind::Inside,
                    );
                    ui.allocate_new_ui(
                        egui::UiBuilder::new().max_rect(meta_rect.shrink(16.0)),
                        |ui| {
                            ui.label(
                                RichText::new("Details")
                                    .size(16.0)
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            ui.add_space(12.0);
                            meta_row(ui, pal, "Filename", item.filename.as_ref());
                            meta_row(ui, pal, "Album", &album_name);
                            meta_row(ui, pal, "Date", &format_timestamp(item.effective_ts));
                            meta_row(ui, pal, "Size", &format_bytes(item.size));
                            if item.width > 0 && item.height > 0 {
                                meta_row(
                                    ui,
                                    pal,
                                    "Dimensions",
                                    &format!("{} x {}", item.width, item.height),
                                );
                            }
                            if item.duration_ms > 0 {
                                meta_row(ui, pal, "Duration", &format_duration(item.duration_ms));
                            }
                            meta_row(ui, pal, "Device path", item.path.as_ref());
                            if viewer.loading_full {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("Loading full resolution...")
                                            .size(12.0)
                                            .color(pal.text_secondary),
                                    );
                                });
                            }
                            if let Some(err) = &viewer.load_error {
                                ui.add_space(8.0);
                                ui.label(RichText::new(err).size(11.5).color(pal.warning));
                            }
                        },
                    );
                }
            });

        if close {
            self.viewer = None;
        } else if go_prev {
            self.open_viewer_at(viewer_idx - 1);
        } else if go_next {
            self.open_viewer_at(viewer_idx + 1);
        } else if trigger_video {
            if let (Some(viewer), Some(transport)) =
                (self.viewer.as_mut(), self.active_transport.clone())
            {
                viewer.video_opening = true;
                let gen = viewer.gen;
                let rid = RemoteId(item.remote_id.to_string());
                let filename = item.filename.to_string();
                let temp_dir = self.settings.cache_dir.join("video_tmp");
                let tx = self.event_tx.clone();
                self.rt.spawn(async move {
                    let res = stage_video_temp(transport, rid, filename, temp_dir).await;
                    let _ = tx.send(BackendEvent::VideoTempReady { gen, result: res });
                });
            }
        }
    }

    fn render_first_run_modal(&mut self, ctx: &egui::Context) {
        if self.settings.first_run_acknowledged {
            return;
        }
        let pal = self.palette;
        egui::Window::new("Welcome to RustyPhotos")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(440.0, 0.0))
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Fast, read-only phone gallery over USB.")
                        .size(16.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "RustyPhotos scans your phone's shared photo and video folders to build a local cache (index and small thumbnails) on this PC so browsing stays fast.",
                    )
                    .color(pal.text_secondary),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new(EN.label_read_only)
                        .color(pal.success),
                );
                ui.add_space(12.0);
                let btn = egui::Button::new(RichText::new("Continue").color(pal.accent_text))
                    .fill(pal.accent);
                if ui.add(btn).clicked() {
                    self.settings.first_run_acknowledged = true;
                    self.persist_settings();
                }
            });
    }
}

impl eframe::App for RustyPhotosApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        self.handle_global_keys(ctx);

        self.render_sidebar(ctx);
        self.render_topbar(ctx);

        let pal = self.palette;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_canvas)
                    .inner_margin(egui::Margin::symmetric(16, 12)),
            )
            .show(ctx, |ui| match self.view {
                GalleryView::Albums => self.render_albums_view(ui),
                GalleryView::Settings => self.render_settings_view(ui),
                _ => self.render_gallery_grid(ui),
            });

        if self.viewer.is_some() {
            self.render_viewer_overlay(ctx);
        }
        self.render_first_run_modal(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(cancel) = self.scan_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(cancel) = self.export_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        for temp in self.temp_video_files.drain(..) {
            let _ = std::fs::remove_file(temp);
        }
        self.persist_settings();
    }
}

async fn discover_and_connect(prefer_adb: bool, tx: mpsc::UnboundedSender<BackendEvent>) {
    if prefer_adb && adb_available() {
        if let Ok(adb_devs) = list_adb_devices().await {
            if let Some(dev) = adb_devs.into_iter().next() {
                if !dev.authorized {
                    let _ = tx.send(BackendEvent::ConnectFailed {
                        state: DeviceState::NotTrusted,
                        message: "Accept the USB debugging prompt on your Android phone."
                            .to_string(),
                    });
                    return;
                }
                let tr: Arc<dyn DeviceTransport> =
                    Arc::new(AdbTransport::new(dev.serial, dev.model));
                match tr.connect().await {
                    Ok(info) => {
                        let _ = tx.send(BackendEvent::Connected {
                            info,
                            transport: tr,
                        });
                        return;
                    }
                    Err(e) => warn!("ADB connect fallback to WPD: {e}"),
                }
            }
        }
    }

    match enumerate_wpd_devices() {
        Ok(list) => {
            let Some(dev) = list.into_iter().next() else {
                let _ = tx.send(BackendEvent::ConnectFailed {
                    state: DeviceState::Disconnected,
                    message: EN.hint_android_usb.to_string(),
                });
                return;
            };
            let tr: Arc<dyn DeviceTransport> = if dev.kind == DeviceKind::Iphone {
                Arc::new(IosTransport::new(dev.wpd_id, dev.name))
            } else {
                Arc::new(WpdTransport::new(dev.wpd_id, dev.name, dev.kind))
            };
            match tr.connect().await {
                Ok(info) => {
                    let _ = tx.send(BackendEvent::Connected {
                        info,
                        transport: tr,
                    });
                }
                Err(rp_core::TransportError::Locked(msg)) => {
                    let _ = tx.send(BackendEvent::ConnectFailed {
                        state: DeviceState::Locked,
                        message: msg,
                    });
                }
                Err(rp_core::TransportError::NotTrusted(msg))
                | Err(rp_core::TransportError::PermissionDenied(msg)) => {
                    let _ = tx.send(BackendEvent::ConnectFailed {
                        state: DeviceState::NotTrusted,
                        message: msg,
                    });
                }
                Err(e) => {
                    let _ = tx.send(BackendEvent::ConnectFailed {
                        state: DeviceState::Error(e.to_string()),
                        message: e.to_string(),
                    });
                }
            }
        }
        Err(e) => {
            let _ = tx.send(BackendEvent::ConnectFailed {
                state: DeviceState::Error(e.to_string()),
                message: e.to_string(),
            });
        }
    }
}

async fn load_full_image(
    transport: Arc<dyn DeviceTransport>,
    rid: RemoteId,
    filename: String,
) -> Result<(u32, u32, Vec<u8>, u32, u32), String> {
    let mut reader = transport
        .open_stream(&rid)
        .await
        .map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if raw.len() + n > 64 * 1024 * 1024 {
            return Err("Image exceeds 64 MB viewer safety limit.".to_string());
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let fmt = rp_core::classify_extension(&filename);
    if fmt.is_some_and(|f| f.requires_wic()) {
        let f = rp_thumbs::windows_codecs::decode_with_wic(&raw).map_err(|e| e.to_string())?;
        return Ok((f.width, f.height, f.rgba, f.width, f.height));
    }
    decode_bytes_to_rgba(&raw, None, 2560)
        .map(|d| (d.width, d.height, d.rgba, d.source_width, d.source_height))
        .or_else(|_| {
            rp_thumbs::windows_codecs::decode_with_wic(&raw)
                .map(|f| (f.width, f.height, f.rgba, f.width, f.height))
        })
        .map_err(|e| e.to_string())
}

async fn stage_video_temp(
    transport: Arc<dyn DeviceTransport>,
    rid: RemoteId,
    filename: String,
    temp_dir: PathBuf,
) -> Result<PathBuf, String> {
    tokio::fs::create_dir_all(&temp_dir)
        .await
        .map_err(|e| e.to_string())?;
    let safe = filename
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    let target = temp_dir.join(safe);
    let mut reader = transport
        .open_stream(&rid)
        .await
        .map_err(|e| e.to_string())?;
    let mut file = tokio::fs::File::create(&target)
        .await
        .map_err(|e| e.to_string())?;
    use tokio::io::AsyncWriteExt;
    let mut buf = [0u8; 128 * 1024];
    loop {
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(target)
}

fn open_with_system_player(path: &Path) {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let wide_path: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let _ = ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(wide_path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

fn paint_image_cover(
    painter: &egui::Painter,
    rect: Rect,
    tex_id: egui::TextureId,
    img_size: egui::Vec2,
    rounding: f32,
) {
    if img_size.x <= 0.0 || img_size.y <= 0.0 {
        return;
    }
    let rect_aspect = rect.width() / rect.height().max(1.0);
    let img_aspect = img_size.x / img_size.y;
    let uv = if img_aspect > rect_aspect {
        let keep = rect_aspect / img_aspect;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let keep = img_aspect / rect_aspect;
        let pad = (1.0 - keep) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    };
    let _ = rounding;
    painter.image(tex_id, rect, uv, Color32::WHITE);
}

fn meta_row(ui: &mut Ui, pal: Palette, label: &str, value: &str) {
    ui.label(RichText::new(label).size(11.0).color(pal.text_muted));
    ui.label(RichText::new(value).size(12.5).color(pal.text_primary));
    ui.add_space(6.0);
}

fn format_timestamp(unix_secs: i64) -> String {
    Local
        .timestamp_opt(unix_secs, 0)
        .single()
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "Unknown".to_string())
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut s: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        s.push_str("...");
        s
    }
}

fn disambiguate_album_names(mut albums: Vec<Album>) -> Vec<Album> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for album in &albums {
        *counts.entry(album.name.clone()).or_default() += 1;
    }
    for album in &mut albums {
        if counts.get(&album.name).copied().unwrap_or(0) > 1 {
            if let Some((parent, _)) = album.path.rsplit_once('/') {
                if let Some(grand) = parent.rsplit('/').next().filter(|s| !s.is_empty()) {
                    album.name = format!("{grand} / {}", album.name);
                }
            }
        }
    }
    albums
}
