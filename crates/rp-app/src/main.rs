//! RustyPhotos binary entry point, rolling log initialization, and optional headless stress bench.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod components;
mod exporter;
mod grid;
mod icons;
mod settings;
mod theme;
mod updater;

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use chrono::TimeZone;
use rp_core::{
    classify_extension, DeviceKind, DeviceTransport, MediaFilter, MediaKind, RemoteId, SortOrder,
};
use rp_index::{parse_exif_header, run_index_scan, IndexDb, ScanOptions};
use rp_thumbs::decode_and_resize_to_jpeg;
use rp_thumbs::windows_codecs::{decode_with_wic, extract_video_poster};
use rp_transport::{enumerate_wpd_devices, IosTransport, MockTransport, WpdTransport};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

use crate::app::{LaunchOptions, RustyPhotosApp};
use crate::grid::GridLayout;
use crate::settings::{app_data_dir, load_settings};

fn main() -> Result<()> {
    updater::cleanup_old_exe();
    let args: Vec<String> = std::env::args().collect();
    let mock_count = parse_usize_flag(&args, "--mock-count");
    let bench_count = parse_usize_flag(&args, "--bench-stress");
    let probe_device = args.iter().any(|a| a == "--probe-device");
    let theme_override = parse_str_flag(&args, "--theme").and_then(|s| match s.as_str() {
        "dark" => Some(rp_core::ThemeMode::Dark),
        "light" => Some(rp_core::ThemeMode::Light),
        "system" => Some(rp_core::ThemeMode::System),
        _ => None,
    });
    let scale_override = parse_str_flag(&args, "--scale").and_then(|s| s.parse::<f32>().ok());
    let initial_view = parse_str_flag(&args, "--view").and_then(|s| match s.as_str() {
        "photos" => Some(rp_core::GalleryView::AllPhotos),
        "videos" => Some(rp_core::GalleryView::AllVideos),
        "albums" => Some(rp_core::GalleryView::Albums),
        "bin" => Some(rp_core::GalleryView::RecycleBin),
        "settings" => Some(rp_core::GalleryView::Settings),
        _ => None,
    });
    let skip_first_run = args.iter().any(|a| a == "--skip-first-run");
    let select_first = args.iter().any(|a| a == "--select-first");
    let open_dropdown_dates =
        parse_str_flag(&args, "--open-dropdown").is_some_and(|s| s == "dates");
    let seed_bin = parse_usize_flag(&args, "--seed-bin").unwrap_or(0);
    let mark_first_failed = args.iter().any(|a| a == "--mark-first-failed");
    let data_dir_override = parse_str_flag(&args, "--data-dir").map(std::path::PathBuf::from);

    let base_dir = data_dir_override.unwrap_or_else(app_data_dir);
    let log_dir = base_dir.join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let file_appender = tracing_appender::rolling::daily(&log_dir, "rustyphotos.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(non_blocking)
        .with_ansi(false)
        .try_init();

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?,
    );

    if let Some(count) = bench_count {
        return run_headless_stress_bench(&rt, count);
    }
    if probe_device {
        return run_live_device_probe(&rt);
    }

    let settings = load_settings(&base_dir);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("RustyPhotos")
        .with_inner_size([1240.0, 780.0])
        .with_min_inner_size([720.0, 480.0]);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let launch = LaunchOptions {
        mock_count,
        theme_override,
        scale_override,
        initial_view,
        skip_first_run,
        select_first,
        open_dropdown_dates,
        seed_bin,
        mark_first_failed,
    };

    eframe::run_native(
        "RustyPhotos",
        native_options,
        Box::new(move |cc| {
            RustyPhotosApp::new(cc, base_dir, settings, rt, launch)
                .map(|app| Box::new(app) as Box<dyn eframe::App>)
                .map_err(|e| {
                    Box::new(std::io::Error::other(e.to_string()))
                        as Box<dyn std::error::Error + Send + Sync>
                })
        }),
    )
    .map_err(|e| anyhow::anyhow!("eframe failed: {e}"))
}

fn parse_usize_flag(args: &[String], flag: &str) -> Option<usize> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1)?.parse::<usize>().ok()
}

fn parse_str_flag(args: &[String], flag: &str) -> Option<String> {
    let pos = args.iter().position(|a| a == flag)?;
    args.get(pos + 1).cloned()
}

fn load_window_icon() -> Option<egui::IconData> {
    let png = include_bytes!("../assets/icon_256.png");
    let img = image::load_from_memory(png).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn run_headless_stress_bench(rt: &tokio::runtime::Runtime, count: usize) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = IndexDb::open(&tmp.path().join("bench.db"))?;
    let transport: Arc<dyn DeviceTransport> = Arc::new(MockTransport::synthetic(count));

    let t0 = Instant::now();
    let info = rt.block_on(transport.connect())?;
    let (tx, _rx) = mpsc::unbounded_channel();
    let prog = rt.block_on(run_index_scan(
        Arc::clone(&transport),
        &info,
        db.clone(),
        ScanOptions { batch_size: 1000 },
        Arc::new(AtomicBool::new(false)),
        tx,
    ))?;
    let scan_ms = t0.elapsed().as_millis();

    let t1 = Instant::now();
    let items = db.query_summaries(&info.id.0, &MediaFilter::default(), SortOrder::NewestFirst)?;
    let query_ms = t1.elapsed().as_millis();

    let t2 = Instant::now();
    let mut layout = GridLayout::default();
    layout.rebuild(&items, 1280.0, 168.0);
    let layout_ms = t2.elapsed().as_millis();

    let t3 = Instant::now();
    let visible = layout.visible_row_range(50_000.0, 900.0, 1);
    let slice_us = t3.elapsed().as_micros();

    // Measure thumbnail decode/resize throughput across 200 synthetic frames.
    let sample_n = 200.min(count);
    let t4 = Instant::now();
    for i in 0..sample_n {
        if let Ok(Some(raw)) =
            rt.block_on(transport.read_thumbnail(&rp_core::RemoteId(format!("mock-{i}"))))
        {
            let _ = decode_and_resize_to_jpeg(&raw, None, 256, 82)?;
        }
    }
    let thumb_s = t4.elapsed().as_secs_f64().max(0.001);

    println!(
        "bench_items={count} scan_ms={scan_ms} scan_rate={:.0}/s query_ms={query_ms} layout_ms={layout_ms} rows={} visible_rows={} slice_us={slice_us} thumb_sample={sample_n} thumb_rate={:.1}/s",
        prog.items_per_sec,
        layout.rows.len(),
        visible.len(),
        sample_n as f64 / thumb_s
    );
    Ok(())
}

fn run_live_device_probe(rt: &tokio::runtime::Runtime) -> Result<()> {
    let devices = enumerate_wpd_devices()?;
    println!("wpd_devices={}", devices.len());
    for dev in &devices {
        println!(
            "device name={:?} manufacturer={:?} kind={:?} id={}",
            dev.name, dev.manufacturer, dev.kind, dev.wpd_id
        );
    }
    let Some(dev) = devices.into_iter().next() else {
        println!("probe_status=no_device");
        return Ok(());
    };

    let transport: Arc<dyn DeviceTransport> = if dev.kind == DeviceKind::Iphone {
        Arc::new(IosTransport::new(dev.wpd_id, dev.name))
    } else {
        Arc::new(WpdTransport::new(dev.wpd_id, dev.name, dev.kind))
    };

    let t_conn = Instant::now();
    let info = rt.block_on(transport.connect())?;
    println!(
        "connected name={:?} kind={:?} transport={} ms={}",
        info.name,
        info.kind,
        info.transport_name,
        t_conn.elapsed().as_millis()
    );

    let tmp = tempfile::tempdir()?;
    let db = IndexDb::open(&tmp.path().join("probe.db"))?;
    let (tx, _rx) = mpsc::unbounded_channel();

    let t_scan1 = Instant::now();
    let p1 = rt.block_on(run_index_scan(
        Arc::clone(&transport),
        &info,
        db.clone(),
        ScanOptions { batch_size: 250 },
        Arc::new(AtomicBool::new(false)),
        tx.clone(),
    ))?;
    println!(
        "scan1 found={} added={} updated={} removed={} albums={} aborted={} ms={} rate={:.1}/s",
        p1.found,
        p1.added,
        p1.updated,
        p1.removed,
        p1.albums,
        p1.aborted,
        t_scan1.elapsed().as_millis(),
        p1.items_per_sec
    );

    let albums = db.list_albums(&info.id.0)?;
    for album in albums.iter().take(20) {
        println!("album name={:?} count={}", album.name, album.item_count);
    }

    let items = db.query_summaries(&info.id.0, &MediaFilter::default(), SortOrder::NewestFirst)?;
    let mut ext_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut missing_ts = 0usize;
    let mut missing_dims = 0usize;
    let mut videos_with_dur = 0usize;
    let mut total_videos = 0usize;
    let mut total_photos = 0usize;
    for item in &items {
        let ext = classify_extension(&item.filename)
            .map(|f| f.badge_label().to_string())
            .unwrap_or_else(|| "OTHER".to_string());
        *ext_counts.entry(ext).or_default() += 1;
        if item.effective_ts <= 0 {
            missing_ts += 1;
        }
        if item.width == 0 || item.height == 0 {
            missing_dims += 1;
        }
        if item.kind == MediaKind::Video {
            total_videos += 1;
            if item.duration_ms > 0 {
                videos_with_dur += 1;
            }
        } else {
            total_photos += 1;
        }
    }
    println!(
        "summary total={} photos={} videos={} videos_with_duration={} missing_ts={} missing_dims={} formats={:?}",
        items.len(),
        total_photos,
        total_videos,
        videos_with_dur,
        missing_ts,
        missing_dims,
        ext_counts
    );

    if let Some(newest) = items.first() {
        let local_dt = chrono::Local
            .timestamp_opt(newest.effective_ts, 0)
            .single()
            .map(|dt| dt.format("%Y-%m-%d %H:%M:%S %z").to_string())
            .unwrap_or_else(|| "invalid".to_string());
        println!(
            "sample_newest kind={:?} ext={:?} size={} effective_ts={} local_time=\"{}\" dims={}x{} dur_ms={}",
            newest.kind,
            classify_extension(&newest.filename).map(|f| f.badge_label()),
            newest.size,
            newest.effective_ts,
            local_dt,
            newest.width,
            newest.height,
            newest.duration_ms
        );
    }

    // Probe up to 3 Camera photos specifically (messaging apps strip EXIF and thumbnails).
    let camera_photos: Vec<_> = items
        .iter()
        .filter(|m| {
            m.kind == MediaKind::Photo
                && m.path.to_ascii_lowercase().contains("/camera/")
                && classify_extension(&m.filename).is_some_and(|f| !f.requires_wic())
        })
        .take(3)
        .collect();
    for (idx, cam) in camera_photos.iter().enumerate() {
        let rid = RemoteId(cam.remote_id.to_string());
        let wpd_th = rt.block_on(transport.read_thumbnail(&rid));
        let hdr = rt.block_on(transport.read_range(&rid, 0..131_072));
        let wpd_len = match wpd_th {
            Ok(Some(ref b)) => format!("ok({})", b.len()),
            Ok(None) => "none".to_string(),
            Err(ref e) => format!("err({e})"),
        };
        match hdr {
            Ok(bytes) => {
                let exif = parse_exif_header(&bytes);
                println!(
                    "camera_probe idx={} size={} wpd_thumb={} taken_at={:?} orient={:?} dims={:?}x{:?} ifd1_bytes={}",
                    idx + 1,
                    cam.size,
                    wpd_len,
                    exif.taken_at,
                    exif.orientation,
                    exif.width,
                    exif.height,
                    exif.embedded_thumbnail.as_ref().map(|b| b.len()).unwrap_or(0)
                );
                if idx == 0 {
                    if let Ok(full) =
                        rt.block_on(read_all_capped(&transport, &rid, 32 * 1024 * 1024))
                    {
                        match decode_and_resize_to_jpeg(&full, exif.orientation, 256, 82) {
                            Ok((j, w, h)) => println!(
                                "camera_full_decode ok orig={}x{} thumb_bytes={}",
                                w,
                                h,
                                j.len()
                            ),
                            Err(e) => println!("camera_full_decode err={e}"),
                        }
                    }
                }
            }
            Err(e) => println!("camera_probe idx={} hdr_err={e}", idx + 1),
        }
    }

    // Test embedded WPD thumbnail + EXIF header range read on up to 5 photos.
    let mut wpd_thumb_ok = 0usize;
    let mut exif_ts_ok = 0usize;
    let mut exif_thumb_ok = 0usize;
    let mut decode_ok = 0usize;
    let mut tested_photos = 0usize;
    for item in items.iter().filter(|m| m.kind == MediaKind::Photo).take(5) {
        tested_photos += 1;
        let rid = RemoteId(item.remote_id.to_string());
        let t_th = Instant::now();
        match rt.block_on(transport.read_thumbnail(&rid)) {
            Ok(Some(bytes)) => {
                wpd_thumb_ok += 1;
                let dec = decode_and_resize_to_jpeg(&bytes, None, 256, 82);
                if dec.is_ok() {
                    decode_ok += 1;
                }
                println!(
                    "photo_thumb idx={tested_photos} bytes={} decode_ok={} ms={}",
                    bytes.len(),
                    dec.is_ok(),
                    t_th.elapsed().as_millis()
                );
            }
            Ok(None) => println!(
                "photo_thumb idx={tested_photos} none ms={}",
                t_th.elapsed().as_millis()
            ),
            Err(e) => println!("photo_thumb idx={tested_photos} err={e}"),
        }

        match rt.block_on(transport.read_range(&rid, 0..131_072)) {
            Ok(hdr) => {
                let exif = parse_exif_header(&hdr);
                if exif.taken_at.is_some() {
                    exif_ts_ok += 1;
                }
                if exif.embedded_thumbnail.is_some() {
                    exif_thumb_ok += 1;
                }
                println!(
                    "photo_exif idx={tested_photos} hdr_bytes={} taken_at={:?} orient={:?} dims={:?}x{:?} ifd1_bytes={}",
                    hdr.len(),
                    exif.taken_at,
                    exif.orientation,
                    exif.width,
                    exif.height,
                    exif.embedded_thumbnail.as_ref().map(|b| b.len()).unwrap_or(0)
                );
            }
            Err(e) => println!("photo_exif idx={tested_photos} err={e}"),
        }
    }
    println!(
        "photo_probe tested={tested_photos} wpd_thumb_ok={wpd_thumb_ok} decode_ok={decode_ok} exif_ts_ok={exif_ts_ok} exif_thumb_ok={exif_thumb_ok}"
    );

    // Optional HEIC WIC codec probe if any HEIC/HEIF file is present.
    if let Some(heic) = items.iter().find(|m| {
        classify_extension(&m.filename).is_some_and(|f| f.requires_wic())
            && m.size <= 32 * 1024 * 1024
    }) {
        let rid = RemoteId(heic.remote_id.to_string());
        match rt.block_on(read_all_capped(&transport, &rid, 32 * 1024 * 1024)) {
            Ok(raw) => match decode_with_wic(&raw) {
                Ok(f) => println!("wic_heic ok dims={}x{}", f.width, f.height),
                Err(e) => println!("wic_heic err={e}"),
            },
            Err(e) => println!("wic_heic stream_err={e}"),
        }
    } else {
        println!("wic_heic skipped=no_heic_on_device");
    }

    // Video WPD thumbnail + Media Foundation poster probe on 1 small video (<= 40 MB).
    if let Some(vid) = items
        .iter()
        .find(|m| m.kind == MediaKind::Video && m.size > 0 && m.size <= 40 * 1024 * 1024)
    {
        let rid = RemoteId(vid.remote_id.to_string());
        match rt.block_on(transport.read_thumbnail(&rid)) {
            Ok(Some(b)) => println!("video_wpd_thumb ok bytes={}", b.len()),
            Ok(None) => println!("video_wpd_thumb none"),
            Err(e) => println!("video_wpd_thumb err={e}"),
        }
        let ext = std::path::Path::new(vid.filename.as_ref())
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4");
        match rt.block_on(read_all_capped(&transport, &rid, 40 * 1024 * 1024)) {
            Ok(raw) => {
                if let Ok(tf) = tempfile::Builder::new()
                    .suffix(&format!(".{ext}"))
                    .tempfile()
                {
                    if std::fs::write(tf.path(), &raw).is_ok() {
                        match extract_video_poster(tf.path()) {
                            Ok(f) => println!(
                                "mf_video ok dims={}x{} duration_ms={:?} file_bytes={} reported_dur_ms={}",
                                f.width, f.height, f.duration_ms, raw.len(), vid.duration_ms
                            ),
                            Err(e) => println!("mf_video err={e}"),
                        }
                    }
                }
            }
            Err(e) => println!("mf_video stream_err={e}"),
        }
    } else {
        println!("mf_video skipped=no_small_video");
    }

    // Incremental reconnect diff check (second scan should see 0 changes on identical library).
    let t_scan2 = Instant::now();
    let p2 = rt.block_on(run_index_scan(
        transport,
        &info,
        db,
        ScanOptions { batch_size: 250 },
        Arc::new(AtomicBool::new(false)),
        tx,
    ))?;
    println!(
        "scan2 found={} added={} updated={} removed={} aborted={} ms={}",
        p2.found,
        p2.added,
        p2.updated,
        p2.removed,
        p2.aborted,
        t_scan2.elapsed().as_millis()
    );
    Ok(())
}

async fn read_all_capped(
    transport: &Arc<dyn DeviceTransport>,
    rid: &RemoteId,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let mut reader = transport.open_stream(rid).await?;
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if (out.len() as u64 + n as u64) > max_bytes {
            anyhow::bail!("file exceeds probe cap");
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}
