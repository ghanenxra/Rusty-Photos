//! Main `eframe`/`egui` application: Windows 11 Fluent-style gallery UI, Recycle Bin with
//! `Del` / `Ctrl+Z` undo and confirmed permanent deletion, All Photos folder include filter,
//! full-screen zoom/pan viewer, multi-select exporter, and settings.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use chrono::{Local, TimeZone};
use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, Id, Key, Layout, Rect, RichText,
    ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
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

use crate::components::{
    action_button, dropdown_button, dropdown_width, fluent_checkbox, icon_button, search_box,
    segmented_control, size_slider, ButtonVariant,
};
use crate::exporter::{export_items, export_library_by_folder};
use crate::grid::{GridLayout, LayoutRow, GRID_GAP};
use crate::icons::{self, Icon};
use crate::settings::save_settings;
use crate::theme::{
    Palette, ALBUM_CARD_W, CONTROL_H, FOCUS_RING_W, FONT_BODY, FONT_CAPTION, FONT_SECONDARY,
    FONT_SECTION, FONT_TITLE, ICON_SIZE, INSPECTOR_W, RADIUS_CARD, RADIUS_CHECK, RADIUS_CONTROL,
    RADIUS_PILL, RADIUS_THUMB, SECTION_HEADER_H, SETTINGS_MAX_W, SIDEBAR_W, SPACE_1, SPACE_2,
    SPACE_3, SPACE_4, SPACE_5, SPACE_6, TOOLBAR_H, TRANSITION_SECS,
};
use crate::updater::{self, ReleaseInfo};

const MAX_GPU_TEXTURES: usize = 240;

/// Startup overrides passed from CLI flags (used for testing / deterministic screenshots).
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub mock_count: Option<usize>,
    pub theme_override: Option<ThemeMode>,
    pub scale_override: Option<f32>,
    pub initial_view: Option<GalleryView>,
    pub skip_first_run: bool,
    pub select_first: bool,
    pub open_dropdown_dates: bool,
    pub seed_bin: usize,
    pub mark_first_failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderPickPurpose {
    ExportSelected,
    BackupGallery,
    CacheDir,
}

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
        media_id: i64,
        image: Result<(u32, u32, Vec<u8>, u32, u32), String>,
    },
    VideoTempReady {
        gen: u64,
        result: Result<PathBuf, String>,
    },
    FolderPicked {
        purpose: FolderPickPurpose,
        path: Option<PathBuf>,
    },
    ExportUpdate(ExportProgress),
    ExportFinished(ExportResult),
    PermanentDeleteFinished {
        deleted_ids: Vec<i64>,
        deleted_hashes: Vec<String>,
        failed: usize,
        first_error: Option<String>,
    },
    UpdateCheckFinished(Result<Option<ReleaseInfo>, String>),
    UpdateDownloadProgress {
        tag: String,
        downloaded: u64,
        total: u64,
    },
    UpdateDownloadFinished(Result<PathBuf, String>),
}

#[derive(Debug, Clone)]
enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        tag: String,
        downloaded: u64,
        total: u64,
    },
    Error(String),
}

struct ViewerState {
    media_id: i64,
    index: usize,
    zoom: f32,
    pan: egui::Vec2,
    show_metadata: bool,
    gen: u64,
    full_texture: Option<(i64, TextureHandle)>,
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

#[derive(Debug, Clone)]
struct Toast {
    message: String,
    can_undo: bool,
    open_folder: Option<PathBuf>,
    is_error: bool,
    created_at: Instant,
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
    bin_count: u64,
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

    // Recycle Bin undo stack (most recent batch of soft-deleted item IDs) + confirmation modal.
    undo_stack: Vec<Vec<i64>>,
    confirm_permanent_delete: Option<Vec<MediaSummary>>,
    permanent_delete_busy: bool,
    toast: Option<Toast>,

    viewer: Option<ViewerState>,
    viewer_gen: Arc<AtomicU64>,

    export_conflict: ExportConflict,
    export_progress: Option<ExportProgress>,
    export_cancel: Option<Arc<AtomicBool>>,

    cache_stats: CacheStats,
    confirm_clear_cache: bool,
    temp_video_files: Vec<PathBuf>,
    scale_override: Option<f32>,
    applied_scale: bool,
    chrome_dark_applied: Option<bool>,
    pending_select_first: bool,
    pending_open_dates_dropdown: bool,
    pending_seed_bin: usize,
    pending_mark_first_failed: bool,
    update_state: UpdateState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DatePreset {
    All,
    Last7Days,
    Last30Days,
    LastYear,
}

impl DatePreset {
    const ALL: [DatePreset; 4] = [Self::All, Self::Last7Days, Self::Last30Days, Self::LastYear];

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
    /// Construct the application, install Segoe UI Variable fonts, restore cache, and start watcher.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        base_dir: PathBuf,
        mut settings: AppSettings,
        rt: Arc<Runtime>,
        launch: LaunchOptions,
    ) -> anyhow::Result<Self> {
        if let Some(t) = launch.theme_override {
            settings.theme = t;
        }
        if launch.skip_first_run {
            settings.first_run_acknowledged = true;
        }

        Palette::install_fonts(&cc.egui_ctx);
        let palette = Palette::resolve(settings.theme);
        palette.apply(&cc.egui_ctx);

        let db = IndexDb::open(&settings.cache_dir.join("index.db"))?;
        let cache = ThumbCache::open(
            &settings.cache_dir,
            settings.max_cache_mb.saturating_mul(1024 * 1024),
        )?;
        if cache.was_upgraded() {
            info!("Thumbnail cache version upgraded; resetting thumb_state rows to regenerate");
            let _ = db.reset_all_thumb_states();
        }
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

        let initial_view = launch.initial_view.unwrap_or(GalleryView::AllPhotos);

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
            view: initial_view,
            filter_kind: None,
            date_preset: DatePreset::All,
            search_text: String::new(),
            albums: Vec::new(),
            bin_count: 0,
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
            undo_stack: Vec::new(),
            confirm_permanent_delete: None,
            permanent_delete_busy: false,
            toast: None,
            viewer: None,
            viewer_gen: Arc::new(AtomicU64::new(0)),
            export_conflict: ExportConflict::Rename,
            export_progress: None,
            export_cancel: None,
            cache_stats,
            confirm_clear_cache: false,
            temp_video_files: Vec::new(),
            scale_override: launch.scale_override,
            applied_scale: false,
            chrome_dark_applied: None,
            pending_select_first: launch.select_first,
            pending_open_dates_dropdown: launch.open_dropdown_dates,
            pending_seed_bin: launch.seed_bin,
            pending_mark_first_failed: launch.mark_first_failed,
            update_state: UpdateState::Idle,
        };

        if let Some(count) = launch.mock_count {
            app.start_mock_device(count);
        } else {
            // Fresh-launch state: never display the previously cached gallery on startup.
            // Keep SQLite index on disk for fast incremental rescans once a phone connects.
            app.trigger_device_discovery();
        }

        Ok(app)
    }

    fn show_toast(&mut self, message: impl Into<String>, can_undo: bool, is_error: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            can_undo,
            open_folder: None,
            is_error,
            created_at: Instant::now(),
        });
    }

    fn show_export_toast(&mut self, message: impl Into<String>, folder: PathBuf, is_error: bool) {
        self.toast = Some(Toast {
            message: message.into(),
            can_undo: false,
            open_folder: Some(folder),
            is_error,
            created_at: Instant::now(),
        });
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
            self.bin_count = 0;
            self.layout_dirty = true;
            return;
        };

        if let Ok(albums) = self.db.list_albums(&device_id) {
            self.albums = disambiguate_album_names(albums);
        }
        self.bin_count = self.db.count_recycle_bin(&device_id).unwrap_or(0);

        let is_bin = matches!(self.view, GalleryView::RecycleBin);
        let excluded = if matches!(self.view, GalleryView::AllPhotos) {
            self.settings.excluded_all_photos_albums.clone()
        } else {
            Vec::new()
        };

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
            only_deleted: is_bin,
            excluded_album_paths: excluded,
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
            if let Some(f) = self.focused_index {
                if self.items.is_empty() {
                    self.focused_index = None;
                } else if f >= self.items.len() {
                    self.focused_index = Some(self.items.len() - 1);
                }
            }
        }
    }

    fn clear_displayed_library(&mut self) {
        self.active_device = None;
        self.supports_favorites = false;
        self.status_note.clear();
        self.last_progress = None;
        self.albums.clear();
        self.bin_count = 0;
        self.items.clear();
        self.selected_ids.clear();
        self.last_selected_index = None;
        self.focused_index = None;
        self.viewer = None;
        self.undo_stack.clear();
        self.confirm_permanent_delete = None;
        self.textures.clear();
        self.layout_dirty = true;
    }

    fn toggle_select_all(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let all_selected = self.items.iter().all(|m| self.selected_ids.contains(&m.id));
        if all_selected {
            self.selected_ids.clear();
        } else {
            self.selected_ids = self.items.iter().map(|m| m.id).collect();
        }
    }

    fn move_items_to_recycle_bin(&mut self, ids: Vec<i64>) {
        if ids.is_empty() {
            return;
        }
        // Resolve viewer neighbor from the item list BEFORE soft-deleting and refreshing.
        let viewer_neighbor = self.viewer.as_ref().and_then(|v| {
            if ids.contains(&v.media_id) {
                Some(neighbor_after_removing(&self.items, v.media_id))
            } else {
                None
            }
        });

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        if let Ok(changed) = self.db.move_to_recycle_bin(&ids, now) {
            if changed > 0 {
                if let Some(dev) = self.active_device_id().map(ToOwned::to_owned) {
                    let _ = self.db.refresh_albums(&dev);
                }
                self.undo_stack.push(ids.clone());
                self.selected_ids.clear();
                self.reload_from_db();
                if let Some(next_id_opt) = viewer_neighbor {
                    match next_id_opt.and_then(|nid| self.items.iter().position(|m| m.id == nid)) {
                        Some(idx) => self.open_viewer_at(idx),
                        None => self.viewer = None,
                    }
                }
                self.show_toast(
                    format!("Moved {changed} item(s) to Recycle Bin."),
                    true,
                    false,
                );
            }
        }
    }

    fn undo_last_delete(&mut self) {
        let Some(ids) = self.undo_stack.pop() else {
            // Fallback: if inside Recycle Bin with items, restore selected items or newest item.
            if matches!(self.view, GalleryView::RecycleBin) && !self.items.is_empty() {
                let ids: Vec<i64> = if !self.selected_ids.is_empty() {
                    self.selected_ids.iter().copied().collect()
                } else {
                    vec![self.items[0].id]
                };
                self.restore_items(&ids);
            }
            return;
        };
        self.restore_items(&ids);
    }

    fn restore_items(&mut self, ids: &[i64]) {
        if ids.is_empty() {
            return;
        }
        if let Ok(restored) = self.db.restore_from_recycle_bin(ids) {
            if let Some(dev) = self.active_device_id().map(ToOwned::to_owned) {
                let _ = self.db.refresh_albums(&dev);
            }
            self.selected_ids.clear();
            self.reload_from_db();
            self.show_toast(
                format!("Restored {restored} item(s) from Recycle Bin."),
                false,
                false,
            );
        }
    }

    fn start_permanent_delete(&mut self, targets: Vec<MediaSummary>) {
        let Some(transport) = self.active_transport.clone() else {
            self.confirm_permanent_delete = None;
            self.show_toast(
                "Connect your phone to permanently delete files from it.",
                false,
                true,
            );
            return;
        };
        self.confirm_permanent_delete = None;
        self.permanent_delete_busy = true;
        let tx = self.event_tx.clone();
        let db = self.db.clone();
        let cache = self.cache.clone();
        let device_id = self.active_device_id().map(ToOwned::to_owned);
        self.rt.spawn(async move {
            let mut deleted_ids = Vec::new();
            let mut deleted_hashes = Vec::new();
            let mut failed = 0usize;
            let mut first_error = None;
            for item in targets {
                let rid = RemoteId(item.remote_id.to_string());
                match transport.delete_media(&rid).await {
                    Ok(()) => {
                        deleted_ids.push(item.id);
                        deleted_hashes.push(item.hash.to_string());
                    }
                    Err(e) => {
                        failed += 1;
                        if first_error.is_none() {
                            first_error = Some(format!("{}: {e}", item.filename));
                        }
                    }
                }
            }
            if !deleted_ids.is_empty() {
                let _ = db.delete_media_ids(&deleted_ids);
                if let Some(dev) = device_id {
                    let _ = db.refresh_albums(&dev);
                }
                for h in &deleted_hashes {
                    if let Ok(p) = cache.path_for(h) {
                        let _ = std::fs::remove_file(p);
                    }
                }
            }
            let _ = tx.send(BackendEvent::PermanentDeleteFinished {
                deleted_ids,
                deleted_hashes,
                failed,
                first_error,
            });
        });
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
                    self.items.clear();
                    self.albums.clear();
                    self.layout_dirty = true;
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
                    self.clear_displayed_library();
                }
                BackendEvent::IndexUpdate(prog) => {
                    let done = prog.done;
                    self.last_progress = Some(prog.clone());
                    if done {
                        self.device_state = DeviceState::Ready;
                        if self.pending_seed_bin > 0 && self.bin_count == 0 {
                            let n = self.pending_seed_bin;
                            self.pending_seed_bin = 0;
                            if let Some(dev) = self.active_device_id().map(ToOwned::to_owned) {
                                if let Ok(all) = self.db.query_summaries(
                                    &dev,
                                    &MediaFilter::default(),
                                    self.settings.sort_order,
                                ) {
                                    let ids: Vec<i64> =
                                        all.into_iter().take(n).map(|m| m.id).collect();
                                    if !ids.is_empty() {
                                        let now = SystemTime::now()
                                            .duration_since(UNIX_EPOCH)
                                            .map(|d| d.as_secs() as i64)
                                            .unwrap_or(0);
                                        let _ = self.db.move_to_recycle_bin(&ids, now);
                                        let _ = self.db.refresh_albums(&dev);
                                        self.undo_stack.push(ids);
                                    }
                                }
                            }
                        }
                        self.reload_from_db();
                        if self.pending_mark_first_failed && self.items.len() >= 2 {
                            self.pending_mark_first_failed = false;
                            let fail_id = self.items[1].id;
                            let fail_hash = self.items[1].hash.to_string();
                            let _ = self.db.set_thumb_state(fail_id, ThumbState::Failed);
                            self.textures.remove(&fail_hash);
                            self.items[1].thumb_state = ThumbState::Failed;
                        }
                        if self.pending_select_first && !self.items.is_empty() {
                            self.pending_select_first = false;
                            self.selected_ids.insert(self.items[0].id);
                            self.focused_index = Some(0);
                        }
                        need_db_refresh = false;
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
                BackendEvent::ViewerLoaded {
                    gen,
                    media_id,
                    image,
                } => {
                    if let Some(viewer) = self.viewer.as_mut() {
                        if viewer.gen == gen && viewer.media_id == media_id {
                            viewer.loading_full = false;
                            match image {
                                Ok((w, h, rgba, _, _)) => {
                                    let img = ColorImage::from_rgba_unmultiplied(
                                        [w as usize, h as usize],
                                        &rgba,
                                    );
                                    let tex = ctx.load_texture(
                                        format!("viewer-{media_id}-{gen}"),
                                        img,
                                        TextureOptions::LINEAR,
                                    );
                                    viewer.full_texture = Some((media_id, tex));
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
                BackendEvent::FolderPicked { purpose, path } => {
                    if let Some(dest) = path {
                        match purpose {
                            FolderPickPurpose::ExportSelected => self.begin_export_to(dest),
                            FolderPickPurpose::BackupGallery => self.begin_backup_to(dest),
                            FolderPickPurpose::CacheDir => {
                                self.settings.cache_dir = dest;
                                self.persist_settings();
                                self.show_toast(
                                    "Cache folder updated (takes effect on next launch).",
                                    false,
                                    false,
                                );
                            }
                        }
                    }
                }
                BackendEvent::ExportUpdate(prog) => {
                    if self.export_cancel.is_some() {
                        self.export_progress = Some(prog);
                    }
                }
                BackendEvent::ExportFinished(res) => {
                    self.export_progress = None;
                    self.export_cancel = None;
                    self.thumb_pool.set_paused(false);
                    let folder = res.destination.clone();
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
                    } else if res.skipped > 0 {
                        format!(
                            "Saved {} items ({} skipped) to {}",
                            res.exported,
                            res.skipped,
                            res.destination.display()
                        )
                    } else {
                        format!(
                            "Saved {} items to {}",
                            res.exported,
                            res.destination.display()
                        )
                    };
                    if folder.exists() && res.exported > 0 {
                        self.show_export_toast(summary, folder, res.failed > 0);
                    } else {
                        self.show_toast(summary, false, res.failed > 0);
                    }
                }
                BackendEvent::UpdateCheckFinished(res) => {
                    self.update_state = match res {
                        Ok(Some(info)) => UpdateState::Available(info),
                        Ok(None) => UpdateState::UpToDate,
                        Err(msg) => UpdateState::Error(msg),
                    };
                }
                BackendEvent::UpdateDownloadProgress {
                    tag,
                    downloaded,
                    total,
                } => {
                    self.update_state = UpdateState::Downloading {
                        tag,
                        downloaded,
                        total,
                    };
                }
                BackendEvent::UpdateDownloadFinished(res) => match res {
                    Ok(tmp_exe) => match updater::apply_windows_update(&tmp_exe) {
                        Ok(()) => {
                            self.persist_settings();
                            std::process::exit(0);
                        }
                        Err(msg) => {
                            self.update_state = UpdateState::Error(msg.clone());
                            self.show_toast(msg, false, true);
                        }
                    },
                    Err(msg) => {
                        self.update_state = UpdateState::Error(msg.clone());
                        self.show_toast(msg, false, true);
                    }
                },
                BackendEvent::PermanentDeleteFinished {
                    deleted_ids,
                    deleted_hashes,
                    failed,
                    first_error,
                } => {
                    self.permanent_delete_busy = false;
                    for h in &deleted_hashes {
                        self.textures.remove(h);
                    }
                    self.undo_stack
                        .retain(|batch| batch.iter().any(|id| !deleted_ids.contains(id)));
                    self.selected_ids.clear();
                    self.cache_stats = self.cache.stats().unwrap_or(self.cache_stats);
                    need_db_refresh = true;
                    if failed > 0 {
                        self.show_toast(
                            format!(
                                "Deleted {} item(s), {failed} failed. {}",
                                deleted_ids.len(),
                                first_error.unwrap_or_default()
                            ),
                            false,
                            true,
                        );
                    } else {
                        self.show_toast(
                            format!(
                                "Permanently deleted {} item(s) from phone.",
                                deleted_ids.len()
                            ),
                            false,
                            false,
                        );
                    }
                }
            }
        }

        if let Some(toast) = &self.toast {
            if toast.created_at.elapsed() > Duration::from_secs(7) {
                self.toast = None;
            }
        }

        if need_db_refresh {
            self.last_grid_refresh = Instant::now();
            self.reload_from_db();
        }
        if need_repaint {
            ctx.request_repaint();
        } else if self.export_progress.is_some()
            || self.permanent_delete_busy
            || matches!(
                self.update_state,
                UpdateState::Checking | UpdateState::Downloading { .. }
            )
        {
            ctx.request_repaint_after(Duration::from_millis(80));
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

    fn request_thumbnail(&self, item: &MediaSummary, priority: ThumbPriority, distance: u32) {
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
            distance,
            max_video_probe_bytes: self.settings.max_video_probe_mb.saturating_mul(1024 * 1024),
        });
    }

    fn retry_thumbnail(&mut self, item: &MediaSummary) {
        let _ = self.db.set_thumb_state(item.id, ThumbState::Pending);
        if let Some(row) = self.items.iter_mut().find(|m| m.id == item.id) {
            row.thumb_state = ThumbState::Pending;
        }
        self.textures.remove(item.hash.as_ref());
        self.thumb_pool.reset_retries(Some(item.hash.as_ref()));
        self.request_thumbnail(item, ThumbPriority::Visible, 0);
    }

    fn open_viewer_at(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        let gen = self.viewer_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let item = self.items[index].clone();
        let media_id = item.id;
        let has_transport = self.active_transport.is_some();
        self.viewer = Some(ViewerState {
            media_id,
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
                let gen_ref = Arc::clone(&self.viewer_gen);
                self.rt.spawn(async move {
                    if let Some(loaded) =
                        load_full_image(transport, rid, filename, gen, gen_ref).await
                    {
                        let _ = tx.send(BackendEvent::ViewerLoaded {
                            gen,
                            media_id,
                            image: loaded,
                        });
                    }
                });
            }
        }
    }

    fn spawn_folder_picker(&self, purpose: FolderPickPurpose) {
        let tx = self.event_tx.clone();
        let _ = std::thread::Builder::new()
            .name("rp-folder-pick".to_string())
            .spawn(move || {
                let path = rfd::FileDialog::new().pick_folder();
                let _ = tx.send(BackendEvent::FolderPicked { purpose, path });
            });
    }

    fn start_export(&mut self) {
        if self.active_transport.is_none() {
            self.show_toast("Connect your phone to export original files.", false, true);
            return;
        }
        if self.selected_ids.is_empty() {
            return;
        }
        self.spawn_folder_picker(FolderPickPurpose::ExportSelected);
    }

    fn begin_export_to(&mut self, dest_dir: PathBuf) {
        let Some(transport) = self.active_transport.clone() else {
            self.show_toast("Connect your phone to export original files.", false, true);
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

        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(Arc::clone(&cancel));
        self.thumb_pool.set_paused(true);
        let conflict = self.export_conflict;
        let dest_clone = dest_dir.clone();
        let event_tx = self.event_tx.clone();
        let (prog_tx, mut prog_rx) = mpsc::unbounded_channel();
        let tx_prog = event_tx.clone();
        info!(
            "Starting export of {} item(s) to {}",
            selected.len(),
            dest_dir.display()
        );
        let rt_handle = self.rt.handle().clone();
        self.rt.spawn(async move {
            let handle = rt_handle.spawn(async move {
                export_items(transport, selected, dest_dir, conflict, cancel, prog_tx).await
            });
            // Forward updates directly in order before emitting the guaranteed final event.
            while let Some(prog) = prog_rx.recv().await {
                let _ = tx_prog.send(BackendEvent::ExportUpdate(prog));
            }
            let res = match handle.await {
                Ok(r) => r,
                Err(e) => ExportResult {
                    destination: dest_clone,
                    first_error: Some(format!("Export task stopped unexpectedly: {e}")),
                    failed: 1,
                    ..ExportResult::default()
                },
            };
            let _ = event_tx.send(BackendEvent::ExportFinished(res));
        });
    }

    fn begin_backup_to(&mut self, dest_dir: PathBuf) {
        let Some(transport) = self.active_transport.clone() else {
            self.show_toast("Connect your phone to back up the library.", false, true);
            return;
        };
        let Some(device_id) = self.active_device_id().map(ToOwned::to_owned) else {
            self.show_toast("No indexed device to back up.", false, true);
            return;
        };
        let Ok(items_with_folders) = self.db.list_active_with_album(&device_id) else {
            self.show_toast("Failed to read library list for backup.", false, true);
            return;
        };
        if items_with_folders.is_empty() {
            self.show_toast("No media items found to back up.", false, false);
            return;
        }

        let cancel = Arc::new(AtomicBool::new(false));
        self.export_cancel = Some(Arc::clone(&cancel));
        self.thumb_pool.set_paused(true);
        let dest_clone = dest_dir.clone();
        let event_tx = self.event_tx.clone();
        let (prog_tx, mut prog_rx) = mpsc::unbounded_channel();
        let tx_prog = event_tx.clone();
        info!(
            "Starting full per-folder backup of {} item(s) to {}",
            items_with_folders.len(),
            dest_dir.display()
        );
        let rt_handle = self.rt.handle().clone();
        self.rt.spawn(async move {
            // Skip already-backed-up files so re-running backup copies only new media.
            let handle = rt_handle.spawn(async move {
                export_library_by_folder(
                    transport,
                    items_with_folders,
                    dest_dir,
                    ExportConflict::Skip,
                    cancel,
                    prog_tx,
                )
                .await
            });
            while let Some(prog) = prog_rx.recv().await {
                let _ = tx_prog.send(BackendEvent::ExportUpdate(prog));
            }
            let res = match handle.await {
                Ok(r) => r,
                Err(e) => ExportResult {
                    destination: dest_clone,
                    first_error: Some(format!("Backup task stopped unexpectedly: {e}")),
                    failed: 1,
                    ..ExportResult::default()
                },
            };
            let _ = event_tx.send(BackendEvent::ExportFinished(res));
        });
    }

    fn persist_settings(&self) {
        let _ = save_settings(&self.base_dir, &self.settings);
    }

    fn handle_global_keys(&mut self, ctx: &egui::Context) {
        if self.confirm_permanent_delete.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.confirm_permanent_delete = None;
            }
            return;
        }

        // Ctrl+Z undoes the latest move to Recycle Bin (when not typing in a text box).
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::Z)) {
            self.undo_last_delete();
            return;
        }

        // Ctrl+A toggles Select all for the active gallery view/folder.
        if !ctx.wants_keyboard_input()
            && self.viewer.is_none()
            && !matches!(self.view, GalleryView::Albums | GalleryView::Settings)
            && ctx.input(|i| i.modifiers.ctrl && i.key_pressed(Key::A))
        {
            self.toggle_select_all();
            return;
        }

        if let Some(media_id) = self.viewer.as_ref().map(|v| v.media_id) {
            let resolved_idx = self.items.iter().position(|m| m.id == media_id);
            let len = self.items.len();
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.viewer = None;
                return;
            }
            if let Some(viewer_idx) = resolved_idx {
                if ctx.input(|i| i.key_pressed(Key::ArrowRight)) && viewer_idx + 1 < len {
                    self.open_viewer_at(viewer_idx + 1);
                    return;
                }
                if ctx.input(|i| i.key_pressed(Key::ArrowLeft)) && viewer_idx > 0 {
                    self.open_viewer_at(viewer_idx - 1);
                    return;
                }
                if ctx.input(|i| i.key_pressed(Key::Delete)) {
                    let item = self.items[viewer_idx].clone();
                    if matches!(self.view, GalleryView::RecycleBin) {
                        self.confirm_permanent_delete = Some(vec![item]);
                    } else {
                        self.move_items_to_recycle_bin(vec![item.id]);
                    }
                    return;
                }
            }
            return;
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        if ctx.input(|i| i.key_pressed(Key::Delete))
            && !matches!(self.view, GalleryView::Albums | GalleryView::Settings)
        {
            let target_items: Vec<MediaSummary> = if !self.selected_ids.is_empty() {
                self.items
                    .iter()
                    .filter(|m| self.selected_ids.contains(&m.id))
                    .cloned()
                    .collect()
            } else if let Some(idx) = self.focused_index {
                self.items.get(idx).cloned().into_iter().collect()
            } else {
                Vec::new()
            };
            if !target_items.is_empty() {
                if matches!(self.view, GalleryView::RecycleBin) {
                    self.confirm_permanent_delete = Some(target_items);
                } else {
                    let ids = target_items.into_iter().map(|m| m.id).collect();
                    self.move_items_to_recycle_bin(ids);
                }
                return;
            }
        }

        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if !self.selected_ids.is_empty() {
                self.selected_ids.clear();
            } else if matches!(self.view, GalleryView::Album(_)) {
                self.view = GalleryView::Albums;
                self.reload_from_db();
            }
        }

        let zoom_delta = ctx.input(|i| {
            if i.modifiers.ctrl {
                if i.raw_scroll_delta.y.abs() > 0.1 {
                    i.raw_scroll_delta.y
                } else {
                    i.smooth_scroll_delta.y
                }
            } else {
                0.0
            }
        });
        if zoom_delta.abs() > 0.1 {
            // Consume wheel delta so Ctrl+scroll resizes thumbnails without scrolling the gallery.
            ctx.input_mut(|i| {
                i.raw_scroll_delta = egui::Vec2::ZERO;
                i.smooth_scroll_delta = egui::Vec2::ZERO;
                i.events
                    .retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
            });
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
            .exact_width(SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg_sidebar)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_4 as i8)),
            )
            .show(ctx, |ui| {
                // Brand title
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    icons::paint(ui.painter(), rect, Icon::Photos, pal.accent);
                    ui.label(
                        RichText::new(EN.app_name)
                            .font(Palette::semibold(16.0))
                            .color(pal.text_primary),
                    );
                });
                ui.add_space(SPACE_4);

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
                if self.sidebar_row(
                    ui,
                    Icon::Trash,
                    EN.nav_recycle_bin,
                    matches!(self.view, GalleryView::RecycleBin),
                    if self.bin_count > 0 {
                        Some(self.bin_count as usize)
                    } else {
                        None
                    },
                ) {
                    self.view = GalleryView::RecycleBin;
                    self.filter_kind = None;
                    self.selected_ids.clear();
                    self.reload_from_db();
                }

                if !self.albums.is_empty() {
                    ui.add_space(SPACE_4);
                    ui.label(
                        RichText::new("Folders")
                            .font(Palette::semibold(FONT_CAPTION))
                            .color(pal.text_caption),
                    );
                    ui.add_space(SPACE_1);
                    let footer_reserve = 128.0_f32;
                    let list_h = (ui.available_height() - footer_reserve).max(0.0);
                    if list_h >= CONTROL_H {
                        let slot = Rect::from_min_size(
                            ui.cursor().min,
                            vec2(ui.available_width(), list_h),
                        );
                        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(slot), |ui| {
                            ScrollArea::vertical()
                                .id_salt("sidebar_albums")
                                .max_height(list_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let snapshot = self.albums.clone();
                                    for album in snapshot.iter().take(30) {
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
                        });
                    }
                }

                ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                    ui.add_space(SPACE_1);
                    self.render_sidebar_device_card(ui);
                    ui.add_space(SPACE_2);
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
                    ui.add_space(SPACE_2);
                });
            });
    }

    fn render_sidebar_device_card(&self, ui: &mut Ui) {
        let pal = self.palette;
        let (title, sub, icon, color) = match &self.device_state {
            DeviceState::Disconnected => (
                "No phone".to_string(),
                "Connect over USB".to_string(),
                Icon::Usb,
                pal.text_caption,
            ),
            DeviceState::Connecting => (
                "Connecting...".to_string(),
                "Checking USB".to_string(),
                Icon::Usb,
                pal.warning,
            ),
            DeviceState::Locked => (
                "Phone locked".to_string(),
                "Unlock screen".to_string(),
                Icon::Lock,
                pal.warning,
            ),
            DeviceState::NotTrusted => (
                "Trust required".to_string(),
                "Tap Allow on phone".to_string(),
                Icon::Lock,
                pal.warning,
            ),
            DeviceState::Ready => {
                let name = self
                    .active_device
                    .as_ref()
                    .map(|d| truncate_label(&d.name, 20))
                    .unwrap_or_else(|| "Phone".to_string());
                (name, "Connected".to_string(), Icon::Shield, pal.success)
            }
            DeviceState::Indexing {
                found,
                thumbs_ready,
            } => (
                format!("Indexing {found}"),
                format!("{thumbs_ready} previews ready"),
                Icon::Refresh,
                pal.accent,
            ),
            DeviceState::Error(_) => (
                "Device error".to_string(),
                "Check USB cable".to_string(),
                Icon::Warning,
                pal.destructive_text,
            ),
        };

        egui::Frame::NONE
            .fill(pal.card)
            .shadow(pal.card_elevation())
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
            .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(ICON_SIZE, ICON_SIZE), Sense::hover());
                    icons::paint(ui.painter(), r, icon, color);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                        ui.label(
                            RichText::new(title)
                                .font(Palette::semibold(FONT_SECONDARY))
                                .color(pal.text_primary),
                        );
                        ui.label(
                            RichText::new(sub)
                                .font(Palette::regular(FONT_CAPTION))
                                .color(pal.text_caption),
                        );
                    });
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
        let desired = vec2(ui.available_width(), CONTROL_H);
        let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
        let id = resp.id;
        let ease = |raw: f32| 1.0 - (1.0 - raw).powi(3);
        let act = ease(
            ui.ctx()
                .animate_bool_with_time(id.with("a"), active, TRANSITION_SECS),
        );
        let hov = ease(ui.ctx().animate_bool_with_time(
            id.with("h"),
            !active && resp.hovered(),
            TRANSITION_SECS,
        ));
        let prs = ease(ui.ctx().animate_bool_with_time(
            id.with("p"),
            resp.is_pointer_button_down_on(),
            TRANSITION_SECS,
        ));

        let idle_bg = Palette::lerp_color(Color32::TRANSPARENT, pal.hover, hov);
        let bg = Palette::lerp_color(idle_bg, pal.selected, act.max(prs));
        ui.painter()
            .rect_filled(rect, CornerRadius::same(RADIUS_CONTROL as u8), bg);

        if act > 0.01 {
            let bar_h = 16.0 * act;
            let bar_rect =
                Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, bar_h));
            ui.painter()
                .rect_filled(bar_rect, CornerRadius::same(2), pal.accent);
        }

        if resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(RADIUS_CONTROL as u8),
                Stroke::new(1.0_f32, pal.focus_hairline),
                egui::StrokeKind::Inside,
            );
            ui.painter().rect_stroke(
                rect.expand(1.5),
                CornerRadius::same((RADIUS_CONTROL + 1.5) as u8),
                Stroke::new(FOCUS_RING_W, pal.accent),
                egui::StrokeKind::Outside,
            );
        }

        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + SPACE_3 + 4.0, rect.center().y),
            vec2(ICON_SIZE, ICON_SIZE),
        );
        let fg = Palette::lerp_color(pal.text_secondary, pal.text_primary, act.max(hov));
        icons::paint(ui.painter(), icon_rect, icon, fg);
        ui.painter().text(
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            truncate_label(label, 17),
            if active {
                Palette::semibold(FONT_BODY)
            } else {
                Palette::regular(FONT_BODY)
            },
            fg,
        );
        if let Some(n) = count {
            ui.painter().text(
                pos2(rect.right() - SPACE_2, rect.center().y),
                Align2::RIGHT_CENTER,
                n.to_string(),
                Palette::regular(FONT_CAPTION),
                pal.text_caption,
            );
        }
        resp.clicked()
    }

    /// Contextual borderless 52 px top header:
    /// - Gallery pages: SegmentedControl, SearchBox, date/sort dropdowns, SizeSlider, Refresh.
    /// - Recycle Bin: page title left, Undo / Empty bin right (no filters).
    /// - Settings: page title left (no filters).
    fn render_toolbar(&mut self, ctx: &egui::Context) {
        let pal = self.palette;
        let is_settings = matches!(self.view, GalleryView::Settings);
        let is_bin = matches!(self.view, GalleryView::RecycleBin);
        let force_dates = self.pending_open_dates_dropdown;
        self.pending_open_dates_dropdown = false;

        egui::TopBottomPanel::top("rp_toolbar")
            .exact_height(TOOLBAR_H)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(SPACE_4 as i8, SPACE_2 as i8)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);

                    if is_settings {
                        ui.label(
                            RichText::new(EN.nav_settings)
                                .font(Palette::semibold(FONT_TITLE))
                                .color(pal.text_primary),
                        );
                        return;
                    }

                    if is_bin {
                        ui.label(
                            RichText::new(EN.nav_recycle_bin)
                                .font(Palette::semibold(FONT_TITLE))
                                .color(pal.text_primary),
                        );
                        if !self.items.is_empty() {
                            ui.add_space(SPACE_1);
                            ui.label(
                                RichText::new(format!("{} items", self.items.len()))
                                    .font(Palette::regular(FONT_SECONDARY))
                                    .color(pal.text_caption),
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                            if action_button(
                                ui,
                                pal,
                                EN.action_empty_bin,
                                Some(Icon::Trash),
                                ButtonVariant::Destructive,
                                !self.items.is_empty() && !self.permanent_delete_busy,
                            )
                            .clicked()
                            {
                                self.confirm_permanent_delete = Some(self.items.clone());
                            }
                            if action_button(
                                ui,
                                pal,
                                EN.action_undo,
                                Some(Icon::Undo),
                                ButtonVariant::Secondary,
                                !self.undo_stack.is_empty() || !self.items.is_empty(),
                            )
                            .clicked()
                            {
                                self.undo_last_delete();
                            }
                        });
                        return;
                    }

                    // Left: SegmentedControl (All / Photos / Videos)
                    let seg_idx = match self.filter_kind {
                        None => 0,
                        Some(MediaKind::Photo) => 1,
                        Some(MediaKind::Video) => 2,
                    };
                    if let Some(next_idx) = segmented_control(
                        ui,
                        pal,
                        "media_kind",
                        &["All", "Photos", "Videos"],
                        seg_idx,
                    ) {
                        self.filter_kind = match next_idx {
                            1 => Some(MediaKind::Photo),
                            2 => Some(MediaKind::Video),
                            _ => None,
                        };
                        if matches!(self.view, GalleryView::AllVideos) && next_idx != 2 {
                            self.view = GalleryView::AllPhotos;
                        }
                        self.reload_from_db();
                    }

                    let date_labels: [&str; 4] = [
                        DatePreset::All.label(),
                        DatePreset::Last7Days.label(),
                        DatePreset::Last30Days.label(),
                        DatePreset::LastYear.label(),
                    ];
                    let date_idx = DatePreset::ALL
                        .iter()
                        .position(|p| *p == self.date_preset)
                        .unwrap_or(0);
                    let sort_idx = match self.settings.sort_order {
                        SortOrder::NewestFirst => 0,
                        SortOrder::OldestFirst => 1,
                    };
                    let sort_labels = [EN.label_newest, EN.label_oldest];

                    // Compute exact right-cluster width from measured widget sizes so SearchBox
                    // never overlaps dropdowns at 100% or 150% scaling.
                    let avail = ui.available_width();
                    let date_w = dropdown_width(ui, date_labels[date_idx], true);
                    let sort_w = dropdown_width(ui, sort_labels[sort_idx], true);
                    let slider_w = 132.0;
                    let right_base = date_w + SPACE_2 + sort_w + SPACE_2 + CONTROL_H;
                    let show_slider = avail >= right_base + slider_w + SPACE_2 + 128.0;
                    let right_w = if show_slider {
                        right_base + slider_w + SPACE_2
                    } else {
                        right_base
                    };
                    let search_w = (avail - right_w - SPACE_2 * 2.0).min(260.0);
                    if search_w >= 112.0
                        && search_box(ui, pal, &mut self.search_text, EN.label_search, search_w)
                    {
                        self.reload_from_db();
                    }

                    // Right cluster aligned on the exact same 32 px midline
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);

                        if icon_button(
                            ui,
                            pal,
                            "rescan_btn",
                            Icon::Refresh,
                            "Rescan connected phone",
                            true,
                        )
                        .clicked()
                        {
                            if let (Some(info), Some(tr)) =
                                (self.active_device.clone(), self.active_transport.clone())
                            {
                                self.start_index_scan(info, tr);
                            } else {
                                self.trigger_device_discovery();
                            }
                        }

                        if show_slider
                            && size_slider(ui, pal, &mut self.settings.thumb_size_px, 84.0, 280.0)
                        {
                            self.layout_dirty = true;
                        }

                        if let Some(next_sort) = dropdown_button(
                            ui,
                            pal,
                            "sort_order",
                            Some(Icon::ArrowUpDown),
                            &sort_labels,
                            sort_idx,
                            false,
                        ) {
                            self.settings.sort_order = if next_sort == 0 {
                                SortOrder::NewestFirst
                            } else {
                                SortOrder::OldestFirst
                            };
                            self.persist_settings();
                            self.reload_from_db();
                        }

                        if let Some(next_date) = dropdown_button(
                            ui,
                            pal,
                            "date_preset",
                            Some(Icon::Calendar),
                            &date_labels,
                            date_idx,
                            force_dates,
                        ) {
                            self.date_preset = DatePreset::ALL[next_date];
                            self.reload_from_db();
                        }
                    });
                });
            });
    }

    fn render_context_bars(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        let card_pal = pal.on_card();

        // Selection / Recycle Bin / Export contextual action bar
        let is_bin = matches!(self.view, GalleryView::RecycleBin);
        let show_selection = !self.selected_ids.is_empty();
        let show_export = self.export_progress.is_some();
        let show_toast = self.toast.is_some();
        let show_indexing = matches!(self.device_state, DeviceState::Indexing { .. })
            && self.last_progress.is_some();

        if show_export {
            if let Some(prog) = self.export_progress.clone() {
                egui::Frame::NONE
                    .fill(pal.card)
                    .shadow(pal.card_elevation())
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
                    .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let frac = if prog.total == 0 {
                                0.0
                            } else {
                                prog.completed as f32 / prog.total as f32
                            };
                            ui.add(
                                egui::ProgressBar::new(frac)
                                    .desired_width(240.0)
                                    .fill(pal.accent)
                                    .text(format!(
                                        "Saving {}/{} ({})",
                                        prog.completed,
                                        prog.total,
                                        format_bytes(prog.bytes_copied)
                                    )),
                            );
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_cancel,
                                None,
                                ButtonVariant::Secondary,
                                true,
                            )
                            .clicked()
                            {
                                if let Some(c) = self.export_cancel.as_ref() {
                                    c.store(true, Ordering::Relaxed);
                                }
                            }
                        });
                    });
                ui.add_space(SPACE_2);
            }
        } else if show_selection {
            egui::Frame::NONE
                .fill(pal.card)
                .shadow(pal.card_elevation())
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
                .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(SPACE_2, SPACE_2);
                        ui.label(
                            RichText::new(format!("{} selected", self.selected_ids.len()))
                                .font(Palette::semibold(FONT_BODY))
                                .color(pal.text_primary),
                        );

                        if is_bin {
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_restore,
                                Some(Icon::Undo),
                                ButtonVariant::Primary,
                                true,
                            )
                            .clicked()
                            {
                                let ids: Vec<i64> = self.selected_ids.iter().copied().collect();
                                self.restore_items(&ids);
                            }
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_delete_forever,
                                Some(Icon::Trash),
                                ButtonVariant::Destructive,
                                !self.permanent_delete_busy,
                            )
                            .clicked()
                            {
                                let targets = self
                                    .items
                                    .iter()
                                    .filter(|m| self.selected_ids.contains(&m.id))
                                    .cloned()
                                    .collect();
                                self.confirm_permanent_delete = Some(targets);
                            }
                        } else {
                            let conflict_idx = match self.export_conflict {
                                ExportConflict::Rename => 0,
                                ExportConflict::Skip => 1,
                                ExportConflict::Overwrite => 2,
                            };
                            if let Some(next_c) = dropdown_button(
                                ui,
                                card_pal,
                                "export_conflict",
                                None,
                                &[
                                    "If exists: Rename",
                                    "If exists: Skip",
                                    "If exists: Overwrite",
                                ],
                                conflict_idx,
                                false,
                            ) {
                                self.export_conflict = match next_c {
                                    1 => ExportConflict::Skip,
                                    2 => ExportConflict::Overwrite,
                                    _ => ExportConflict::Rename,
                                };
                            }
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_export,
                                Some(Icon::Download),
                                ButtonVariant::Primary,
                                true,
                            )
                            .clicked()
                            {
                                self.start_export();
                            }
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_delete,
                                Some(Icon::Trash),
                                ButtonVariant::Destructive,
                                true,
                            )
                            .clicked()
                            {
                                let ids: Vec<i64> = self.selected_ids.iter().copied().collect();
                                self.move_items_to_recycle_bin(ids);
                            }
                        }

                        let all_selected = !self.items.is_empty()
                            && self.items.iter().all(|m| self.selected_ids.contains(&m.id));
                        if action_button(
                            ui,
                            card_pal,
                            if all_selected {
                                EN.action_deselect_all
                            } else {
                                EN.action_select_all
                            },
                            Some(Icon::Check),
                            ButtonVariant::Secondary,
                            !self.items.is_empty(),
                        )
                        .clicked()
                        {
                            self.toggle_select_all();
                        }

                        if action_button(
                            ui,
                            card_pal,
                            "Clear",
                            Some(Icon::Close),
                            ButtonVariant::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            self.selected_ids.clear();
                        }
                    });
                });
            ui.add_space(SPACE_2);
        }

        if show_toast {
            if let Some(toast) = self.toast.clone() {
                egui::Frame::NONE
                    .fill(pal.card)
                    .shadow(pal.card_elevation())
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
                    .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_2 as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&toast.message)
                                    .font(Palette::regular(FONT_BODY))
                                    .color(if toast.is_error {
                                        pal.destructive_text
                                    } else {
                                        pal.text_primary
                                    }),
                            );
                            if let Some(folder) = toast.open_folder.clone() {
                                if action_button(
                                    ui,
                                    card_pal,
                                    EN.action_open_folder,
                                    Some(Icon::Folder),
                                    ButtonVariant::Secondary,
                                    true,
                                )
                                .clicked()
                                {
                                    open_with_system_player(&folder);
                                }
                            }
                            if toast.can_undo
                                && action_button(
                                    ui,
                                    card_pal,
                                    EN.action_undo,
                                    Some(Icon::Undo),
                                    ButtonVariant::Secondary,
                                    true,
                                )
                                .clicked()
                            {
                                self.undo_last_delete();
                            }
                            if icon_button(
                                ui,
                                card_pal,
                                "dismiss_toast",
                                Icon::Close,
                                "Dismiss",
                                true,
                            )
                            .clicked()
                            {
                                self.toast = None;
                            }
                        });
                    });
                ui.add_space(SPACE_2);
            }
        }

        if show_indexing {
            if let Some(p) = &self.last_progress {
                egui::Frame::NONE
                    .fill(pal.card)
                    .shadow(pal.card_elevation())
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
                    .inner_margin(egui::Margin::symmetric(SPACE_3 as i8, SPACE_1 as i8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new(format!(
                                    "Scanning device: {} found ({} new, {} albums, {:.0} items/s)",
                                    p.found, p.added, p.albums, p.items_per_sec
                                ))
                                .font(Palette::regular(FONT_SECONDARY))
                                .color(pal.text_secondary),
                            );
                        });
                    });
                ui.add_space(SPACE_2);
            }
        }
    }

    fn render_albums_view(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        if self.albums.is_empty() {
            self.render_empty_state(ui);
            return;
        }
        ScrollArea::vertical().show(ui, |ui| {
            ui.label(
                RichText::new("Albums & folders")
                    .font(Palette::semibold(FONT_TITLE))
                    .color(pal.text_primary),
            );
            ui.add_space(SPACE_3);
            let gap = SPACE_3;
            let avail_w = ui.available_width().max(ALBUM_CARD_W);
            let cols = (((avail_w + gap) / (ALBUM_CARD_W + gap)).floor() as usize).max(1);
            let albums = self.albums.clone();

            egui::Grid::new("albums_grid")
                .spacing(vec2(gap, gap))
                .show(ui, |ui| {
                    for (i, album) in albums.iter().enumerate() {
                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(ALBUM_CARD_W, ALBUM_CARD_W + 40.0),
                            Sense::click(),
                        );
                        let ease = |raw: f32| 1.0 - (1.0 - raw).powi(3);
                        let hov = ease(ui.ctx().animate_bool_with_time(
                            resp.id.with("h"),
                            resp.hovered(),
                            TRANSITION_SECS,
                        ));
                        let prs = ease(ui.ctx().animate_bool_with_time(
                            resp.id.with("p"),
                            resp.is_pointer_button_down_on(),
                            TRANSITION_SECS,
                        ));
                        let bg = Palette::lerp_color(
                            Palette::lerp_color(pal.card, pal.hover, hov),
                            pal.selected,
                            prs,
                        );
                        ui.painter().add(
                            pal.card_elevation()
                                .as_shape(rect, CornerRadius::same(RADIUS_CARD as u8)),
                        );
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(RADIUS_CARD as u8), bg);
                        if resp.has_focus() {
                            ui.painter().rect_stroke(
                                rect,
                                CornerRadius::same(RADIUS_CARD as u8),
                                Stroke::new(1.0_f32, pal.focus_hairline),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().rect_stroke(
                                rect.expand(1.5),
                                CornerRadius::same((RADIUS_CARD + 1.5) as u8),
                                Stroke::new(FOCUS_RING_W, pal.accent),
                                egui::StrokeKind::Outside,
                            );
                        }

                        let img_rect = Rect::from_min_size(
                            rect.min + vec2(SPACE_2, SPACE_2),
                            vec2(ALBUM_CARD_W - SPACE_2 * 2.0, ALBUM_CARD_W - 28.0),
                        );
                        ui.painter().rect_filled(
                            img_rect,
                            CornerRadius::same(RADIUS_THUMB as u8),
                            pal.placeholder,
                        );

                        if let Some(hash) = &album.cover_hash {
                            if let Some((tex, tick)) = self.textures.get_mut(hash) {
                                self.tex_clock = self.tex_clock.saturating_add(1);
                                *tick = self.tex_clock;
                                paint_image_cover(ui, img_rect, tex.id(), tex.size_vec2());
                            } else if let Some(cover_id) = album.cover_media_id {
                                if let Some(m) = self.items.iter().find(|x| x.id == cover_id) {
                                    self.request_thumbnail(m, ThumbPriority::Visible, 0);
                                }
                                let icon_r =
                                    Rect::from_center_size(img_rect.center(), vec2(28.0, 28.0));
                                icons::paint(ui.painter(), icon_r, Icon::Folder, pal.text_caption);
                            }
                        }

                        let hidden_in_all = self
                            .settings
                            .excluded_all_photos_albums
                            .contains(&album.path);
                        ui.painter().text(
                            pos2(rect.left() + SPACE_3, img_rect.bottom() + 18.0),
                            Align2::LEFT_CENTER,
                            truncate_label(&album.name, 20),
                            Palette::semibold(FONT_BODY),
                            pal.text_primary,
                        );
                        let subtitle = if hidden_in_all {
                            format!("{} items (hidden in All)", album.item_count)
                        } else {
                            format!("{} items", album.item_count)
                        };
                        ui.painter().text(
                            pos2(rect.left() + SPACE_3, img_rect.bottom() + 36.0),
                            Align2::LEFT_CENTER,
                            subtitle,
                            Palette::regular(FONT_CAPTION),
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
        let is_bin = matches!(self.view, GalleryView::RecycleBin);

        if is_bin {
            if !self.items.is_empty() {
                ui.label(
                    RichText::new(EN.hint_recycle_bin_note)
                        .font(Palette::regular(FONT_SECONDARY))
                        .color(pal.text_secondary),
                );
                ui.add_space(SPACE_2);
            }
        } else {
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
                        .font(Palette::semibold(FONT_TITLE))
                        .color(pal.text_primary),
                );
                ui.add_space(SPACE_2);
                ui.label(
                    RichText::new(format!("{} items", self.items.len()))
                        .font(Palette::regular(FONT_SECONDARY))
                        .color(pal.text_caption),
                );
                if matches!(self.view, GalleryView::AllPhotos)
                    && !self.settings.excluded_all_photos_albums.is_empty()
                {
                    ui.add_space(SPACE_2);
                    ui.label(
                        RichText::new(format!(
                            "{} folder(s) hidden",
                            self.settings.excluded_all_photos_albums.len()
                        ))
                        .font(Palette::regular(FONT_CAPTION))
                        .color(pal.accent),
                    );
                }
                if !self.items.is_empty() {
                    let all_sel = self.items.iter().all(|m| self.selected_ids.contains(&m.id));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_button(
                            ui,
                            pal,
                            if all_sel {
                                EN.action_deselect_all
                            } else {
                                EN.action_select_all
                            },
                            Some(Icon::Check),
                            ButtonVariant::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            self.toggle_select_all();
                        }
                    });
                }
            });
            ui.add_space(SPACE_2);
        }

        if self.items.is_empty() {
            self.render_empty_state(ui);
            return;
        }

        let avail_w = (ui.available_width() - SPACE_3).max(160.0);
        if self.layout_dirty
            || (avail_w - self.grid_layout.cached_width).abs() > 2.0
            || self.grid_layout.cached_count != self.items.len()
        {
            self.grid_layout
                .rebuild(&self.items, avail_w, self.settings.thumb_size_px);
            self.layout_dirty = false;
        }

        let mut clicked_action: Option<(usize, bool, bool)> = None;
        let mut toggle_date_range: Option<(std::ops::Range<usize>, bool)> = None;
        let mut retry_item: Option<MediaSummary> = None;
        let mut to_enqueue: Vec<(MediaSummary, ThumbPriority, u32)> = Vec::new();
        let mut active_hashes: HashSet<String> = HashSet::new();
        let mut tile_rects: Vec<(usize, Rect)> = Vec::new();

        let (view_key, folder_id) = match self.view {
            GalleryView::AllPhotos => ("all", 0i64),
            GalleryView::AllVideos => ("videos", 0),
            GalleryView::Favorites => ("favorites", 0),
            GalleryView::Albums => ("albums", 0),
            GalleryView::Album(id) => ("album", id),
            GalleryView::RecycleBin => ("bin", 0),
            GalleryView::Settings => ("settings", 0),
        };
        let scroll_salt = format!("gallery_scroll_{view_key}_{folder_id}");

        let allow_gallery_scroll = self.viewer.is_none() && !ui.ctx().input(|i| i.modifiers.ctrl);
        ScrollArea::vertical()
            .id_salt(scroll_salt)
            .enable_scrolling(allow_gallery_scroll)
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let (origin_rect, bg_resp) = ui.allocate_exact_size(
                    vec2(avail_w, self.grid_layout.total_height),
                    Sense::click_and_drag(),
                );
                let origin = origin_rect.min;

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
                            range,
                            y,
                            ..
                        } => {
                            let y_pos = origin.y + *y;
                            let cy = y_pos + SECTION_HEADER_H * 0.56;
                            let heading = format!("{label}  ({count})");
                            let head_font = Palette::semibold(FONT_SECTION);
                            let head_w = ui
                                .painter()
                                .layout_no_wrap(
                                    heading.clone(),
                                    head_font.clone(),
                                    pal.text_primary,
                                )
                                .size()
                                .x;
                            ui.painter().text(
                                pos2(origin.x, cy),
                                Align2::LEFT_CENTER,
                                heading,
                                head_font,
                                pal.text_primary,
                            );

                            let sel_count = range
                                .clone()
                                .filter(|&idx| {
                                    self.items
                                        .get(idx)
                                        .is_some_and(|m| self.selected_ids.contains(&m.id))
                                })
                                .count();
                            let all_sel = *count > 0 && sel_count == *count;
                            let part_sel = sel_count > 0 && !all_sel;
                            let chip_lbl = if all_sel {
                                "Selected".to_string()
                            } else if part_sel {
                                format!("{sel_count} selected")
                            } else {
                                "Select".to_string()
                            };
                            let lbl_font = Palette::regular(FONT_CAPTION);
                            let lbl_w = ui
                                .painter()
                                .layout_no_wrap(
                                    chip_lbl.clone(),
                                    lbl_font.clone(),
                                    pal.text_caption,
                                )
                                .size()
                                .x;
                            let chip_w = 16.0 + SPACE_2 + lbl_w + SPACE_2;
                            let chip_rect = Rect::from_min_size(
                                pos2(origin.x + head_w + SPACE_3, cy - 12.0),
                                vec2(chip_w, 24.0),
                            );
                            let chip_resp = ui.interact(
                                chip_rect,
                                Id::new(("date_sel", range.start, *count)),
                                Sense::click(),
                            );
                            let ease = |raw: f32| 1.0 - (1.0 - raw).powi(3);
                            let hov = ease(ui.ctx().animate_bool_with_time(
                                chip_resp.id.with("h"),
                                chip_resp.hovered(),
                                TRANSITION_SECS,
                            ));
                            let chip_bg = if chip_resp.hovered() || all_sel || part_sel {
                                Palette::lerp_color(Color32::TRANSPARENT, pal.hover, hov.max(0.4))
                            } else {
                                Color32::TRANSPARENT
                            };
                            ui.painter().rect_filled(
                                chip_rect,
                                CornerRadius::same(RADIUS_CONTROL as u8),
                                chip_bg,
                            );
                            let box_rect = Rect::from_center_size(
                                pos2(chip_rect.left() + 10.0, cy),
                                vec2(14.0, 14.0),
                            );
                            let box_bg = if all_sel || part_sel {
                                Palette::lerp_color(pal.accent, pal.accent_hover, hov)
                            } else {
                                Palette::lerp_color(pal.control_fill, pal.selected, hov)
                            };
                            ui.painter().rect_filled(
                                box_rect,
                                CornerRadius::same(RADIUS_CHECK as u8),
                                box_bg,
                            );
                            if all_sel {
                                icons::paint(
                                    ui.painter(),
                                    box_rect.shrink(2.5),
                                    Icon::Check,
                                    pal.accent_check,
                                );
                            } else if part_sel {
                                let dash =
                                    Rect::from_center_size(box_rect.center(), vec2(7.0, 2.0));
                                ui.painter().rect_filled(
                                    dash,
                                    CornerRadius::same(1),
                                    pal.accent_check,
                                );
                            }
                            let txt_color = if all_sel || part_sel || chip_resp.hovered() {
                                pal.text_primary
                            } else {
                                pal.text_caption
                            };
                            ui.painter().text(
                                pos2(box_rect.right() + SPACE_1 + 2.0, cy),
                                Align2::LEFT_CENTER,
                                chip_lbl,
                                lbl_font,
                                txt_color,
                            );
                            if chip_resp.clicked() {
                                toggle_date_range = Some((range.clone(), all_sel));
                            }
                        }
                        LayoutRow::Items { range, y, .. } => {
                            let is_margin = *y + tile_sz < viewport.top() || *y > viewport.bottom();
                            let prio = if is_margin {
                                ThumbPriority::Prefetch
                            } else {
                                ThumbPriority::Visible
                            };
                            let vp_mid = viewport.top() + viewport.height() * 0.5;
                            let row_mid = *y + tile_sz * 0.5;
                            let row_dist =
                                ((row_mid - vp_mid).abs() / tile_sz.max(1.0)).round() as u32;

                            for (col_idx, item_idx) in range.clone().enumerate() {
                                let item = &self.items[item_idx];
                                active_hashes.insert(item.hash.to_string());
                                let tx = origin.x + (col_idx as f32) * (tile_sz + GRID_GAP);
                                let ty = origin.y + *y;
                                let rect =
                                    Rect::from_min_size(pos2(tx, ty), vec2(tile_sz, tile_sz));
                                tile_rects.push((item_idx, rect));

                                let resp =
                                    ui.interact(rect, Id::new(("tile", item.id)), Sense::click());
                                let is_sel = self.selected_ids.contains(&item.id);
                                let is_focus = self.focused_index == Some(item_idx);

                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(RADIUS_THUMB as u8),
                                    pal.placeholder,
                                );

                                if let Some((tex, tick)) = self.textures.get_mut(item.hash.as_ref())
                                {
                                    self.tex_clock = self.tex_clock.saturating_add(1);
                                    *tick = self.tex_clock;
                                    paint_image_cover(ui, rect, tex.id(), tex.size_vec2());
                                } else if item.thumb_state == ThumbState::Failed {
                                    let icon_sz = (tile_sz * 0.24).clamp(18.0, 28.0);
                                    let icon_r = Rect::from_center_size(
                                        rect.center() - vec2(0.0, 6.0),
                                        vec2(icon_sz, icon_sz),
                                    );
                                    icons::paint(
                                        ui.painter(),
                                        icon_r,
                                        Icon::ImageOff,
                                        pal.destructive_text,
                                    );
                                    ui.painter().text(
                                        pos2(rect.center().x, icon_r.bottom() + 10.0),
                                        Align2::CENTER_CENTER,
                                        "No preview",
                                        Palette::regular(FONT_CAPTION),
                                        pal.text_caption,
                                    );
                                } else {
                                    to_enqueue.push((item.clone(), prio, row_dist));
                                    let icon = match item.kind {
                                        MediaKind::Photo => Icon::Photos,
                                        MediaKind::Video => Icon::Video,
                                    };
                                    let icon_sz = (tile_sz * 0.22).clamp(16.0, 26.0);
                                    let icon_r = Rect::from_center_size(
                                        rect.center(),
                                        vec2(icon_sz, icon_sz),
                                    );
                                    icons::paint(ui.painter(), icon_r, icon, pal.text_caption);
                                }

                                if item.thumb_state == ThumbState::Failed {
                                    resp.context_menu(|ui| {
                                        if ui.button(EN.action_retry_thumb).clicked() {
                                            retry_item = Some(item.clone());
                                            ui.close_menu();
                                        }
                                    });
                                }

                                if item.kind == MediaKind::Video {
                                    let badge_text = if item.duration_ms > 0 {
                                        format_duration(item.duration_ms)
                                    } else {
                                        "VIDEO".to_string()
                                    };
                                    let badge_rect = Rect::from_min_size(
                                        pos2(rect.right() - 56.0, rect.bottom() - 22.0),
                                        vec2(52.0, 18.0),
                                    );
                                    ui.painter().rect_filled(
                                        badge_rect,
                                        CornerRadius::same(RADIUS_PILL),
                                        pal.badge_bg,
                                    );
                                    let play_r = Rect::from_center_size(
                                        pos2(badge_rect.left() + 9.0, badge_rect.center().y),
                                        vec2(10.0, 10.0),
                                    );
                                    icons::paint(ui.painter(), play_r, Icon::Play, pal.badge_text);
                                    ui.painter().text(
                                        pos2(badge_rect.right() - 6.0, badge_rect.center().y),
                                        Align2::RIGHT_CENTER,
                                        badge_text,
                                        Palette::semibold(FONT_CAPTION),
                                        pal.badge_text,
                                    );
                                }

                                if is_sel {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(RADIUS_THUMB as u8),
                                        Stroke::new(FOCUS_RING_W, pal.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                    let chk = Rect::from_center_size(
                                        pos2(rect.left() + 14.0, rect.top() + 14.0),
                                        vec2(18.0, 18.0),
                                    );
                                    ui.painter().circle_filled(chk.center(), 9.0, pal.accent);
                                    icons::paint(
                                        ui.painter(),
                                        chk.shrink(3.5),
                                        Icon::Check,
                                        pal.accent_check,
                                    );
                                } else if is_focus {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(RADIUS_THUMB as u8),
                                        Stroke::new(FOCUS_RING_W, pal.accent),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if resp.hovered() {
                                    ui.painter().rect_stroke(
                                        rect,
                                        CornerRadius::same(RADIUS_THUMB as u8),
                                        Stroke::new(1.0_f32, pal.focus_hairline),
                                        egui::StrokeKind::Inside,
                                    );
                                }

                                if resp.clicked() {
                                    let mods = ui.input(|i| i.modifiers);
                                    clicked_action = Some((item_idx, mods.ctrl, mods.shift));
                                }
                            }
                        }
                    }
                }

                if self.drag_select.active {
                    let marquee =
                        Rect::from_two_pos(self.drag_select.origin, self.drag_select.current);
                    ui.painter().rect_filled(
                        marquee,
                        CornerRadius::same(RADIUS_THUMB as u8),
                        pal.focus_hairline,
                    );
                    ui.painter().rect_stroke(
                        marquee,
                        CornerRadius::same(RADIUS_THUMB as u8),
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

        if self.active_transport.is_some() {
            self.thumb_pool.set_active_window(&active_hashes);
        }
        for (item, prio, dist) in to_enqueue {
            self.request_thumbnail(&item, prio, dist);
        }
        if let Some(item) = retry_item {
            self.retry_thumbnail(&item);
        }

        if let Some((range, deselect)) = toggle_date_range {
            for idx in range {
                if let Some(item) = self.items.get(idx) {
                    if deselect {
                        self.selected_ids.remove(&item.id);
                    } else {
                        self.selected_ids.insert(item.id);
                    }
                }
            }
        }

        if let Some((idx, ctrl, shift)) = clicked_action {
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
                ui.add_space(SPACE_6 * 2.0);
                let (icon_rect, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
                let (icon, heading, body, show_connect) =
                    if matches!(self.view, GalleryView::RecycleBin) {
                        (
                            Icon::Trash,
                            "Recycle Bin is empty",
                            EN.hint_recycle_bin_empty,
                            false,
                        )
                    } else {
                        match &self.device_state {
                            DeviceState::Locked => {
                                (Icon::Lock, EN.state_locked, EN.hint_unlock, true)
                            }
                            DeviceState::NotTrusted => {
                                (Icon::Lock, EN.state_not_trusted, EN.hint_iphone_trust, true)
                            }
                            DeviceState::Indexing { found, .. } => (
                                Icon::Phone,
                                EN.state_scanning_phone,
                                if *found > 0 {
                                    "Streaming photos and videos into the gallery..."
                                } else {
                                    "Scanning connected device folders..."
                                },
                                false,
                            ),
                            DeviceState::Ready if !self.search_text.is_empty() => (
                                Icon::Search,
                                "No matching items",
                                "Try clearing your search or changing the active date filter.",
                                false,
                            ),
                            DeviceState::Ready => (
                                Icon::Photos,
                                EN.state_no_media,
                                "No supported photos or videos were found in this view.",
                                false,
                            ),
                            DeviceState::Error(_) => (
                                Icon::Warning,
                                EN.state_error,
                                self.status_note.as_str(),
                                true,
                            ),
                            _ if !self.search_text.is_empty() => (
                                Icon::Search,
                                "No matching items",
                                "Try clearing your search or changing the active date filter.",
                                false,
                            ),
                            _ => (
                                Icon::Phone,
                                EN.state_disconnected,
                                EN.hint_connect_phone,
                                true,
                            ),
                        }
                    };
                icons::paint(ui.painter(), icon_rect, icon, pal.text_caption);
                ui.add_space(SPACE_3);
                ui.label(
                    RichText::new(heading)
                        .font(Palette::semibold(20.0))
                        .color(pal.text_primary),
                );
                ui.add_space(SPACE_2);
                ui.label(
                    RichText::new(body)
                        .font(Palette::regular(FONT_BODY))
                        .color(pal.text_secondary),
                );
                if show_connect {
                    ui.add_space(SPACE_4);
                    ui.horizontal(|ui| {
                        if action_button(
                            ui,
                            pal,
                            EN.action_rescan,
                            Some(Icon::Refresh),
                            ButtonVariant::Secondary,
                            true,
                        )
                        .clicked()
                        {
                            self.trigger_device_discovery();
                        }
                        if action_button(
                            ui,
                            pal,
                            EN.action_demo_mode,
                            Some(Icon::Photos),
                            ButtonVariant::Primary,
                            true,
                        )
                        .clicked()
                        {
                            self.start_mock_device(1200);
                        }
                    });
                    ui.add_space(SPACE_3);
                    ui.label(
                        RichText::new(EN.label_read_only)
                            .font(Palette::regular(FONT_CAPTION))
                            .color(pal.text_caption),
                    );
                }
            });
        });
    }

    fn render_settings_view(&mut self, ui: &mut Ui) {
        let pal = self.palette;
        let card_pal = pal.on_card();
        let mut theme_changed = false;
        let mut sources_changed = false;

        ScrollArea::vertical().show(ui, |ui| {
            let col_w = ui.available_width().min(SETTINGS_MAX_W);
            let pad_x = ((ui.available_width() - col_w) * 0.5).max(0.0);
            ui.horizontal(|ui| {
                ui.add_space(pad_x);
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    ui.add_space(SPACE_2);

                    // Appearance card
                    settings_card(ui, pal, "Appearance", |ui| {
                        let idx = match self.settings.theme {
                            ThemeMode::Dark => 0,
                            ThemeMode::Light => 1,
                            ThemeMode::System => 2,
                        };
                        if let Some(next) = segmented_control(
                            ui,
                            card_pal,
                            "theme_mode",
                            &["Dark", "Light", "System"],
                            idx,
                        ) {
                            self.settings.theme = match next {
                                1 => ThemeMode::Light,
                                2 => ThemeMode::System,
                                _ => ThemeMode::Dark,
                            };
                            theme_changed = true;
                        }
                        ui.add_space(SPACE_2);
                        ui.label(
                            RichText::new(
                                "Choose how RustyPhotos looks, or follow your Windows setting.",
                            )
                            .font(Palette::regular(FONT_SECONDARY))
                            .color(pal.text_secondary),
                        );
                    });
                    ui.add_space(SPACE_5);

                    // All Photos source filter card
                    settings_card(ui, pal, "All Photos folders", |ui| {
                        ui.label(
                            RichText::new(
                                "Choose which phone folders appear in All Photos. Unchecked folders stay accessible under Albums.",
                            )
                            .font(Palette::regular(FONT_SECONDARY))
                            .color(pal.text_secondary),
                        );
                        ui.add_space(SPACE_3);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                            if action_button(
                                ui,
                                card_pal,
                                "Hide messaging apps",
                                Some(Icon::Folder),
                                ButtonVariant::Secondary,
                                !self.albums.is_empty(),
                            )
                            .clicked()
                            {
                                for album in &self.albums {
                                    let lower = format!("{} {}", album.name, album.path)
                                        .to_ascii_lowercase();
                                    let is_messaging = lower.contains("telegram")
                                        || lower.contains("whatsapp")
                                        || lower.contains("snapchat")
                                        || lower.contains("signal");
                                    if is_messaging
                                        && !self
                                            .settings
                                            .excluded_all_photos_albums
                                            .contains(&album.path)
                                    {
                                        self.settings
                                            .excluded_all_photos_albums
                                            .push(album.path.clone());
                                    }
                                }
                                sources_changed = true;
                            }
                            if action_button(
                                ui,
                                card_pal,
                                "Include all",
                                Some(Icon::Check),
                                ButtonVariant::Secondary,
                                !self.settings.excluded_all_photos_albums.is_empty(),
                            )
                            .clicked()
                            {
                                self.settings.excluded_all_photos_albums.clear();
                                sources_changed = true;
                            }
                        });
                        ui.add_space(SPACE_3);

                        if self.albums.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Connect a phone or load the demo library to tune folder visibility.",
                                )
                                .font(Palette::regular(FONT_SECONDARY))
                                .color(pal.text_caption),
                            );
                        } else {
                            for album in &self.albums {
                                let mut included = !self
                                    .settings
                                    .excluded_all_photos_albums
                                    .contains(&album.path);
                                let label = format!("{}  ({})", album.name, album.item_count);
                                if fluent_checkbox(ui, card_pal, &mut included, &label) {
                                    if included {
                                        self.settings
                                            .excluded_all_photos_albums
                                            .retain(|p| p != &album.path);
                                    } else if !self
                                        .settings
                                        .excluded_all_photos_albums
                                        .contains(&album.path)
                                    {
                                        self.settings
                                            .excluded_all_photos_albums
                                            .push(album.path.clone());
                                    }
                                    sources_changed = true;
                                }
                            }
                        }
                    });
                    ui.add_space(SPACE_5);

                    // Backup whole gallery to PC
                    settings_card(ui, pal, "Backup gallery to PC", |ui| {
                        ui.label(
                            RichText::new(
                                "Pick a destination folder to copy every photo and video organized into per-app folders. Duplicate All Photos and All Videos folders are not created.",
                            )
                            .font(Palette::regular(FONT_SECONDARY))
                            .color(pal.text_secondary),
                        );
                        ui.add_space(SPACE_3);
                        let can_backup =
                            self.active_transport.is_some() && self.export_progress.is_none();
                        if action_button(
                            ui,
                            card_pal,
                            "Backup folders to PC",
                            Some(Icon::Download),
                            ButtonVariant::Primary,
                            can_backup,
                        )
                        .clicked()
                        {
                            self.spawn_folder_picker(FolderPickPurpose::BackupGallery);
                        }
                        if self.active_transport.is_none() {
                            ui.add_space(SPACE_2);
                            ui.label(
                                RichText::new("Connect your phone over USB to back up originals.")
                                    .font(Palette::regular(FONT_CAPTION))
                                    .color(pal.text_caption),
                            );
                        }
                    });
                    ui.add_space(SPACE_5);

                    // Cache & connection card
                    settings_card(ui, pal, "Library & Cache", |ui| {
                        ui.label(
                            RichText::new(format!("Location: {}", self.settings.cache_dir.display()))
                                .font(Palette::regular(FONT_SECONDARY))
                                .color(pal.text_secondary),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Used: {} across {} thumbnail files (cap: {} MB)",
                                format_bytes(self.cache_stats.total_bytes),
                                self.cache_stats.files,
                                self.settings.max_cache_mb
                            ))
                            .font(Palette::regular(FONT_CAPTION))
                            .color(pal.text_caption),
                        );
                        ui.add_space(SPACE_3);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                            if action_button(
                                ui,
                                card_pal,
                                "Change folder",
                                Some(Icon::Folder),
                                ButtonVariant::Secondary,
                                true,
                            )
                            .clicked()
                            {
                                self.spawn_folder_picker(FolderPickPurpose::CacheDir);
                            }
                            if action_button(
                                ui,
                                card_pal,
                                EN.action_clear_cache,
                                Some(Icon::Trash),
                                ButtonVariant::Destructive,
                                true,
                            )
                            .clicked()
                            {
                                self.confirm_clear_cache = true;
                            }
                        });

                        ui.add_space(SPACE_3);
                        let mut cap = self.settings.max_cache_mb;
                        let mut probe = self.settings.max_video_probe_mb;
                        ui.scope(|ui| {
                            let v = ui.visuals_mut();
                            v.widgets.inactive.bg_fill = pal.selected;
                            v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, pal.text_primary);
                            v.widgets.hovered.bg_fill = pal.hover;
                            v.selection.bg_fill = pal.accent;
                            if ui
                                .add(egui::Slider::new(&mut cap, 128..=8192).text("Max cache (MB)"))
                                .changed()
                            {
                                self.settings.max_cache_mb = cap;
                                let _ = self.cache.set_max_bytes(cap.saturating_mul(1024 * 1024));
                                self.cache_stats = self.cache.stats().unwrap_or(self.cache_stats);
                                self.persist_settings();
                            }

                            if ui
                                .add(
                                    egui::Slider::new(&mut probe, 20..=500)
                                        .text("Max video probe (MB)"),
                                )
                                .changed()
                            {
                                self.settings.max_video_probe_mb = probe;
                                self.persist_settings();
                            }
                        });

                        ui.add_space(SPACE_2);
                        let mut prefer_adb = self.settings.prefer_adb;
                        let adb_note = if adb_available() {
                            "Prefer ADB over WPD when USB debugging is authorized (adb found)"
                        } else {
                            "Prefer ADB over WPD when available (adb not found on PATH)"
                        };
                        if fluent_checkbox(ui, card_pal, &mut prefer_adb, adb_note) {
                            self.settings.prefer_adb = prefer_adb;
                            self.persist_settings();
                        }
                    });

                    if self.confirm_clear_cache {
                        ui.add_space(SPACE_5);
                        egui::Frame::NONE
                            .fill(pal.card)
                            .shadow(pal.card_elevation())
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
                            .inner_margin(egui::Margin::same(SPACE_5 as i8))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(format!(
                                        "Delete {} of locally cached thumbnails for the current and all previously connected devices? No commands are sent to your phone. Thumbnails regenerate on demand.",
                                        format_bytes(self.cache_stats.total_bytes)
                                    ))
                                    .font(Palette::regular(FONT_BODY))
                                    .color(pal.text_primary),
                                );
                                ui.add_space(SPACE_3);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                                    if action_button(
                                        ui,
                                        card_pal,
                                        "Delete cached thumbnails",
                                        Some(Icon::Trash),
                                        ButtonVariant::Destructive,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        let freed = self.cache_stats.total_bytes;
                                        let _ = self.cache.clear();
                                        let _ = self.db.reset_all_thumb_states();
                                        self.thumb_pool.reset_retries(None);
                                        self.textures.clear();
                                        self.cache_stats = self.cache.stats().unwrap_or_default();
                                        self.confirm_clear_cache = false;
                                        self.reload_from_db();
                                        self.show_toast(
                                            format!(
                                                "Cleared {} of cached thumbnails.",
                                                format_bytes(freed)
                                            ),
                                            false,
                                            false,
                                        );
                                    }
                                    if action_button(
                                        ui,
                                        card_pal,
                                        EN.action_cancel,
                                        None,
                                        ButtonVariant::Secondary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        self.confirm_clear_cache = false;
                                    }
                                });
                            });
                    }

                    ui.add_space(SPACE_5);
                    let mut start_update_check = false;
                    let mut start_update_download: Option<ReleaseInfo> = None;
                    settings_card(ui, pal, "About", |ui| {
                        ui.label(
                            RichText::new(format!("RustyPhotos v{}", env!("CARGO_PKG_VERSION")))
                                .font(Palette::semibold(FONT_BODY))
                                .color(pal.text_primary),
                        );
                        ui.add_space(SPACE_1);
                        ui.label(
                            RichText::new(
                                "Manual check against GitHub Releases (ghanenxra/Rusty-Photos). No automatic checks or telemetry.",
                            )
                            .font(Palette::regular(FONT_CAPTION))
                            .color(pal.text_caption),
                        );
                        ui.add_space(SPACE_3);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                            let busy = matches!(
                                self.update_state,
                                UpdateState::Checking | UpdateState::Downloading { .. }
                            );
                            if action_button(
                                ui,
                                card_pal,
                                "Check for updates",
                                Some(Icon::Refresh),
                                ButtonVariant::Secondary,
                                !busy,
                            )
                            .clicked()
                            {
                                start_update_check = true;
                            }
                            if let UpdateState::Available(info) = &self.update_state {
                                if action_button(
                                    ui,
                                    card_pal,
                                    &format!("Update to {}", info.tag),
                                    Some(Icon::Download),
                                    ButtonVariant::Primary,
                                    true,
                                )
                                .clicked()
                                {
                                    start_update_download = Some(info.clone());
                                }
                            }
                        });
                        match &self.update_state {
                            UpdateState::Idle => {}
                            UpdateState::Checking => {
                                ui.add_space(SPACE_2);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("Checking GitHub Releases...")
                                            .font(Palette::regular(FONT_SECONDARY))
                                            .color(pal.text_secondary),
                                    );
                                });
                            }
                            UpdateState::UpToDate => {
                                ui.add_space(SPACE_2);
                                ui.label(
                                    RichText::new("You are on the latest version.")
                                        .font(Palette::regular(FONT_SECONDARY))
                                        .color(pal.success),
                                );
                            }
                            UpdateState::Available(info) => {
                                ui.add_space(SPACE_2);
                                ui.label(
                                    RichText::new(format!(
                                        "Version {} is available ({}).",
                                        info.tag, info.exe_name
                                    ))
                                    .font(Palette::regular(FONT_SECONDARY))
                                    .color(pal.text_primary),
                                );
                            }
                            UpdateState::Downloading {
                                tag,
                                downloaded,
                                total,
                            } => {
                                ui.add_space(SPACE_2);
                                let frac = if *total > 0 {
                                    (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .desired_width(260.0)
                                        .fill(pal.accent)
                                        .text(format!(
                                            "Downloading {tag}: {}",
                                            format_bytes(*downloaded)
                                        )),
                                );
                            }
                            UpdateState::Error(msg) => {
                                ui.add_space(SPACE_2);
                                ui.label(
                                    RichText::new(msg)
                                        .font(Palette::regular(FONT_SECONDARY))
                                        .color(pal.destructive_text),
                                );
                            }
                        }
                    });
                    if start_update_check {
                        self.update_state = UpdateState::Checking;
                        let tx = self.event_tx.clone();
                        let _ = std::thread::Builder::new()
                            .name("rp-update-check".to_string())
                            .spawn(move || {
                                let res = updater::check_latest_release(env!("CARGO_PKG_VERSION"));
                                let _ = tx.send(BackendEvent::UpdateCheckFinished(res));
                            });
                    }
                    if let Some(info) = start_update_download {
                        let tag = info.tag.clone();
                        self.update_state = UpdateState::Downloading {
                            tag: tag.clone(),
                            downloaded: 0,
                            total: 0,
                        };
                        let tx = self.event_tx.clone();
                        let _ = std::thread::Builder::new()
                            .name("rp-update-dl".to_string())
                            .spawn(move || {
                                let tx_prog = tx.clone();
                                let tag_prog = tag.clone();
                                let res = updater::download_and_verify(&info, move |dl, total| {
                                    let _ = tx_prog.send(BackendEvent::UpdateDownloadProgress {
                                        tag: tag_prog.clone(),
                                        downloaded: dl,
                                        total,
                                    });
                                });
                                let _ = tx.send(BackendEvent::UpdateDownloadFinished(res));
                            });
                    }
                    ui.add_space(SPACE_6);
                });
            });
        });

        if theme_changed {
            self.palette = Palette::resolve(self.settings.theme);
            self.palette.apply(ui.ctx());
            self.chrome_dark_applied = None;
            self.persist_settings();
        }
        if sources_changed {
            self.persist_settings();
            self.reload_from_db();
        }
    }

    fn render_permanent_delete_modal(&mut self, ctx: &egui::Context) {
        let Some(targets) = self.confirm_permanent_delete.clone() else {
            return;
        };
        let pal = self.palette;
        let card_pal = pal.on_card();
        egui::Window::new("Delete permanently from phone?")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(440.0, 0.0))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!(
                        "This will permanently delete {} file(s) from your connected phone. This bypasses the phone's own Trash and cannot be undone.",
                        targets.len()
                    ))
                    .font(Palette::regular(FONT_BODY))
                    .color(pal.text_primary),
                );
                ui.add_space(SPACE_3);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                    if action_button(
                        ui,
                        card_pal,
                        EN.action_delete_forever,
                        Some(Icon::Trash),
                        ButtonVariant::Destructive,
                        true,
                    )
                    .clicked()
                    {
                        self.start_permanent_delete(targets);
                    }
                    if action_button(
                        ui,
                        card_pal,
                        EN.action_cancel,
                        None,
                        ButtonVariant::Secondary,
                        true,
                    )
                    .clicked()
                    {
                        self.confirm_permanent_delete = None;
                    }
                });
            });
    }

    fn render_viewer_overlay(&mut self, ctx: &egui::Context) {
        let Some(target_media_id) = self.viewer.as_ref().map(|v| v.media_id) else {
            return;
        };
        // Always resolve by stable `media_id` so background index refreshes never swap the photo.
        let Some(viewer_idx) = self.items.iter().position(|m| m.id == target_media_id) else {
            self.viewer = None;
            return;
        };
        if let Some(v) = self.viewer.as_mut() {
            v.index = viewer_idx;
        }
        let item = self.items[viewer_idx].clone();
        let album_name = self
            .albums
            .iter()
            .find(|a| a.id == item.album_id)
            .map(|a| a.name.clone())
            .unwrap_or_else(|| "Root".to_string());
        let pal = self.palette;
        let is_bin = matches!(self.view, GalleryView::RecycleBin);

        let mut close = false;
        let mut go_prev = false;
        let mut go_next = false;
        let mut trigger_video = false;
        let mut delete_current = false;
        let mut restore_current = false;

        egui::Area::new(Id::new("rp_viewer_scrim"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(0.0, 0.0))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.painter().rect_filled(screen, 0.0, pal.scrim);

                let viewer = self.viewer.as_mut().expect("viewer checked");
                let meta_w = if viewer.show_metadata {
                    INSPECTOR_W
                } else {
                    0.0
                };

                let top_rect = Rect::from_min_size(screen.min, vec2(screen.width(), TOOLBAR_H));
                ui.painter().rect_filled(top_rect, 0.0, pal.bg_sidebar);
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(top_rect.shrink2(vec2(SPACE_4, SPACE_2))),
                    |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                            if icon_button(
                                ui,
                                pal,
                                "viewer_close",
                                Icon::Close,
                                "Close (Esc)",
                                true,
                            )
                            .clicked()
                            {
                                close = true;
                            }
                            ui.label(
                                RichText::new(item.filename.as_ref())
                                    .font(Palette::semibold(FONT_BODY))
                                    .color(pal.text_primary),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "{} / {}",
                                    viewer.index + 1,
                                    self.items.len()
                                ))
                                .font(Palette::regular(FONT_SECONDARY))
                                .color(pal.text_caption),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing = vec2(SPACE_2, 0.0);
                                if action_button(
                                    ui,
                                    pal,
                                    if viewer.show_metadata {
                                        "Hide info"
                                    } else {
                                        "Info"
                                    },
                                    None,
                                    ButtonVariant::Secondary,
                                    true,
                                )
                                .clicked()
                                {
                                    viewer.show_metadata = !viewer.show_metadata;
                                }
                                if is_bin {
                                    if action_button(
                                        ui,
                                        pal,
                                        EN.action_delete_forever,
                                        Some(Icon::Trash),
                                        ButtonVariant::Destructive,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        delete_current = true;
                                    }
                                    if action_button(
                                        ui,
                                        pal,
                                        EN.action_restore,
                                        Some(Icon::Undo),
                                        ButtonVariant::Primary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        restore_current = true;
                                    }
                                } else if icon_button(
                                    ui,
                                    pal,
                                    "viewer_del",
                                    Icon::Trash,
                                    "Move to Recycle Bin (Del)",
                                    true,
                                )
                                .clicked()
                                {
                                    delete_current = true;
                                }
                                if item.kind == MediaKind::Photo {
                                    if action_button(
                                        ui,
                                        pal,
                                        "100%",
                                        None,
                                        ButtonVariant::Secondary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        viewer.zoom = 1.0;
                                        viewer.pan = egui::Vec2::ZERO;
                                    }
                                    if action_button(
                                        ui,
                                        pal,
                                        "+",
                                        None,
                                        ButtonVariant::Secondary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        viewer.zoom = (viewer.zoom * 1.25).clamp(0.5, 8.0);
                                    }
                                    ui.label(
                                        RichText::new(format!("{:.0}%", viewer.zoom * 100.0))
                                            .font(Palette::regular(FONT_SECONDARY))
                                            .color(pal.text_secondary),
                                    );
                                    if action_button(
                                        ui,
                                        pal,
                                        "-",
                                        None,
                                        ButtonVariant::Secondary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        viewer.zoom = (viewer.zoom / 1.25).clamp(0.5, 8.0);
                                    }
                                }
                            });
                        });
                    },
                );

                let canvas_rect = Rect::from_min_max(
                    pos2(screen.left(), screen.top() + TOOLBAR_H),
                    pos2(screen.right() - meta_w, screen.bottom()),
                );
                let canvas_resp = ui.interact(
                    canvas_rect,
                    Id::new("viewer_canvas"),
                    Sense::click_and_drag(),
                );
                let scroll_y = ui.input(|i| {
                    if i.raw_scroll_delta.y.abs() > 0.1 {
                        i.raw_scroll_delta.y
                    } else {
                        i.smooth_scroll_delta.y
                    }
                });
                if scroll_y.abs() > 0.1 {
                    // Always consume wheel events while viewer is open so background grid never scrolls.
                    ui.ctx().input_mut(|i| {
                        i.raw_scroll_delta = egui::Vec2::ZERO;
                        i.smooth_scroll_delta = egui::Vec2::ZERO;
                        i.events
                            .retain(|ev| !matches!(ev, egui::Event::MouseWheel { .. }));
                    });
                    if canvas_resp.hovered() {
                        let factor = viewer_zoom_factor(scroll_y);
                        viewer.zoom = (viewer.zoom * factor).clamp(0.5, 8.0);
                    }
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

                // Never draw a full-res texture belonging to a different media_id.
                let tex = viewer
                    .full_texture
                    .as_ref()
                    .filter(|(id, _)| *id == item.id)
                    .map(|(_, t)| t)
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
                    let btn_rect =
                        Rect::from_center_size(canvas_rect.center(), vec2(220.0, CONTROL_H + 8.0));
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(btn_rect), |ui| {
                        let label = if viewer.video_opening {
                            "Preparing video..."
                        } else {
                            EN.action_open_video
                        };
                        if action_button(
                            ui,
                            pal,
                            label,
                            Some(Icon::Play),
                            ButtonVariant::Primary,
                            !viewer.video_opening && self.active_transport.is_some(),
                        )
                        .clicked()
                        {
                            trigger_video = true;
                        }
                    });
                }

                if viewer.index > 0 {
                    let prev_r = Rect::from_center_size(
                        pos2(canvas_rect.left() + 30.0, canvas_rect.center().y),
                        vec2(40.0, 56.0),
                    );
                    let resp = ui.interact(prev_r, Id::new("viewer_prev"), Sense::click());
                    ui.painter().rect_filled(
                        prev_r,
                        CornerRadius::same(RADIUS_CONTROL as u8),
                        pal.card,
                    );
                    icons::paint(
                        ui.painter(),
                        prev_r.shrink(10.0),
                        Icon::ChevronLeft,
                        pal.text_primary,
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
                        CornerRadius::same(RADIUS_CONTROL as u8),
                        pal.card,
                    );
                    icons::paint(
                        ui.painter(),
                        next_r.shrink(10.0),
                        Icon::ChevronRight,
                        pal.text_primary,
                    );
                    if resp.clicked() {
                        go_next = true;
                    }
                }

                if viewer.show_metadata {
                    let meta_rect = Rect::from_min_max(
                        pos2(screen.right() - meta_w, screen.top() + TOOLBAR_H),
                        screen.max,
                    );
                    ui.painter().rect_filled(meta_rect, 0.0, pal.bg_sidebar);
                    ui.allocate_new_ui(
                        egui::UiBuilder::new().max_rect(meta_rect.shrink(SPACE_4)),
                        |ui| {
                            ui.label(
                                RichText::new("Details")
                                    .font(Palette::semibold(FONT_SECTION))
                                    .color(pal.text_primary),
                            );
                            ui.add_space(SPACE_3);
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
                                ui.add_space(SPACE_2);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new("Loading full resolution...")
                                            .font(Palette::regular(FONT_SECONDARY))
                                            .color(pal.text_secondary),
                                    );
                                });
                            }
                            if let Some(err) = &viewer.load_error {
                                ui.add_space(SPACE_2);
                                ui.label(
                                    RichText::new(err)
                                        .font(Palette::regular(FONT_CAPTION))
                                        .color(pal.warning),
                                );
                            }
                        },
                    );
                }
            });

        if close {
            self.viewer = None;
        } else if restore_current {
            let next_id_opt = neighbor_after_removing(&self.items, item.id);
            self.restore_items(&[item.id]);
            match next_id_opt.and_then(|nid| self.items.iter().position(|m| m.id == nid)) {
                Some(idx) => self.open_viewer_at(idx),
                None => self.viewer = None,
            }
        } else if delete_current {
            if is_bin {
                self.confirm_permanent_delete = Some(vec![item]);
            } else {
                self.move_items_to_recycle_bin(vec![item.id]);
            }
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
        let card_pal = pal.on_card();
        egui::Window::new("Welcome to RustyPhotos")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(440.0, 0.0))
            .show(ctx, |ui| {
                ui.add_space(SPACE_1);
                ui.label(
                    RichText::new("Fast phone gallery over USB.")
                        .font(Palette::semibold(FONT_SECTION))
                        .color(pal.text_primary),
                );
                ui.add_space(SPACE_2);
                ui.label(
                    RichText::new(
                        "RustyPhotos indexes your phone's shared photo and video folders into a local cache so browsing stays instant.",
                    )
                    .font(Palette::regular(FONT_BODY))
                    .color(pal.text_secondary),
                );
                ui.add_space(SPACE_2);
                ui.label(
                    RichText::new(EN.label_read_only)
                        .font(Palette::regular(FONT_SECONDARY))
                        .color(pal.success),
                );
                ui.add_space(SPACE_3);
                if action_button(
                    ui,
                    card_pal,
                    "Continue",
                    None,
                    ButtonVariant::Primary,
                    true,
                )
                .clicked()
                {
                    self.settings.first_run_acknowledged = true;
                    self.persist_settings();
                }
            });
    }
}

impl eframe::App for RustyPhotosApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.applied_scale {
            if let Some(scale) = self.scale_override {
                ctx.set_pixels_per_point(scale);
            }
            self.applied_scale = true;
        }
        if self.chrome_dark_applied != Some(self.palette.is_dark) {
            self.palette.apply_window_chrome(frame);
            self.chrome_dark_applied = Some(self.palette.is_dark);
        }

        self.drain_events(ctx);
        self.handle_global_keys(ctx);

        self.render_sidebar(ctx);
        self.render_toolbar(ctx);

        let pal = self.palette;
        let content_bg = if pal.is_dark {
            pal.content_surface
        } else {
            pal.bg
        };
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(content_bg)
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::symmetric(SPACE_4 as i8, SPACE_3 as i8)),
            )
            .show(ctx, |ui| {
                self.render_context_bars(ui);
                match self.view {
                    GalleryView::Albums => self.render_albums_view(ui),
                    GalleryView::Settings => self.render_settings_view(ui),
                    _ => self.render_gallery_grid(ui),
                }
            });

        if self.viewer.is_some() {
            self.render_viewer_overlay(ctx);
        }
        self.render_permanent_delete_modal(ctx);
        self.render_first_run_modal(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(cancel) = self.scan_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let Some(cancel) = self.export_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.thumb_pool.set_paused(false);
        for temp in self.temp_video_files.drain(..) {
            let _ = std::fs::remove_file(temp);
        }
        self.persist_settings();
    }
}

fn settings_card(ui: &mut Ui, pal: Palette, heading: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(pal.card)
        .shadow(pal.card_elevation())
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(RADIUS_CARD as u8))
        .inner_margin(egui::Margin::same(SPACE_5 as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(heading)
                    .font(Palette::semibold(FONT_SECTION))
                    .color(pal.text_primary),
            );
            ui.add_space(SPACE_2);
            body(ui);
        });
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
    gen: u64,
    active_gen: Arc<AtomicU64>,
) -> Option<Result<(u32, u32, Vec<u8>, u32, u32), String>> {
    if active_gen.load(Ordering::Relaxed) != gen {
        return None;
    }
    let mut reader = match transport.open_stream(&rid).await {
        Ok(r) => r,
        Err(e) => return Some(Err(e.to_string())),
    };
    let mut raw = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        if active_gen.load(Ordering::Relaxed) != gen {
            return None;
        }
        let n = match reader.read(&mut buf).await {
            Ok(n) => n,
            Err(e) => return Some(Err(e.to_string())),
        };
        if n == 0 {
            break;
        }
        if raw.len() + n > 64 * 1024 * 1024 {
            return Some(Err("Image exceeds 64 MB viewer safety limit.".to_string()));
        }
        raw.extend_from_slice(&buf[..n]);
    }
    if active_gen.load(Ordering::Relaxed) != gen {
        return None;
    }
    let fmt = rp_core::classify_extension(&filename);
    if fmt.is_some_and(|f| f.requires_wic()) {
        return Some(
            rp_thumbs::windows_codecs::decode_with_wic(&raw)
                .map(|f| (f.width, f.height, f.rgba, f.width, f.height))
                .map_err(|e| e.to_string()),
        );
    }
    Some(
        decode_bytes_to_rgba(&raw, None, 2560)
            .map(|d| (d.width, d.height, d.rgba, d.source_width, d.source_height))
            .or_else(|_| {
                rp_thumbs::windows_codecs::decode_with_wic(&raw)
                    .map(|f| (f.width, f.height, f.rgba, f.width, f.height))
            })
            .map_err(|e| e.to_string()),
    )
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

fn paint_image_cover(ui: &Ui, rect: Rect, tex_id: egui::TextureId, img_size: egui::Vec2) {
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
    egui::Image::new((tex_id, img_size))
        .uv(uv)
        .corner_radius(CornerRadius::same(RADIUS_THUMB as u8))
        .paint_at(ui, rect);
}

fn meta_row(ui: &mut Ui, pal: Palette, label: &str, value: &str) {
    ui.label(
        RichText::new(label)
            .font(Palette::regular(FONT_CAPTION))
            .color(pal.text_caption),
    );
    ui.label(
        RichText::new(value)
            .font(Palette::regular(FONT_SECONDARY))
            .color(pal.text_primary),
    );
    ui.add_space(SPACE_2);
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

fn neighbor_after_removing(items: &[MediaSummary], removing_id: i64) -> Option<i64> {
    let idx = items.iter().position(|m| m.id == removing_id)?;
    if idx > 0 {
        items.get(idx - 1).map(|m| m.id)
    } else {
        items.get(idx + 1).map(|m| m.id)
    }
}

/// Gentle, proportional viewer zoom step so trackpads and high-res wheels stay controllable.
fn viewer_zoom_factor(scroll_y: f32) -> f32 {
    1.05_f32.powf((scroll_y / 50.0).clamp(-2.0, 2.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_summary(id: i64) -> MediaSummary {
        MediaSummary {
            id,
            album_id: 1,
            effective_ts: 1_700_000_000,
            size: 100,
            width: 10,
            height: 10,
            duration_ms: 0,
            kind: MediaKind::Photo,
            thumb_state: ThumbState::Ready,
            is_favorite: false,
            hash: Arc::from(format!("h{id}")),
            filename: Arc::from(format!("{id}.jpg")),
            remote_id: Arc::from(format!("r{id}")),
            path: Arc::from(format!("DCIM/{id}.jpg")),
        }
    }

    #[test]
    fn viewer_neighbor_prefers_previous_then_next_then_none() {
        let items = vec![mock_summary(10), mock_summary(20), mock_summary(30)];
        assert_eq!(neighbor_after_removing(&items, 20), Some(10));
        assert_eq!(neighbor_after_removing(&items, 30), Some(20));
        assert_eq!(neighbor_after_removing(&items, 10), Some(20));
        assert_eq!(neighbor_after_removing(&[mock_summary(99)], 99), None);
    }

    #[test]
    fn viewer_zoom_factor_scales_gently_and_clamps() {
        let micro = viewer_zoom_factor(4.0);
        assert!(micro > 1.0 && micro < 1.01);
        let notch_in = viewer_zoom_factor(50.0);
        assert!((notch_in - 1.05).abs() < 0.001);
        let notch_out = viewer_zoom_factor(-50.0);
        assert!((notch_out - (1.0 / 1.05)).abs() < 0.001);
        let huge = viewer_zoom_factor(500.0);
        assert!((huge - 1.05_f32.powf(2.0)).abs() < 0.001);
    }
}
