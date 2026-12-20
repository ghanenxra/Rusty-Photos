//! RustyPhotos binary entry point, rolling log initialization, and optional headless stress bench.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod exporter;
mod grid;
mod icons;
mod settings;
mod theme;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use anyhow::Result;
use rp_core::{DeviceTransport, MediaFilter, SortOrder};
use rp_index::{run_index_scan, IndexDb, ScanOptions};
use rp_thumbs::decode_and_resize_to_jpeg;
use rp_transport::MockTransport;
use tokio::sync::mpsc;
use tracing_subscriber::EnvFilter;

use crate::app::RustyPhotosApp;
use crate::grid::GridLayout;
use crate::settings::{app_data_dir, load_settings};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mock_count = parse_usize_flag(&args, "--mock-count");
    let bench_count = parse_usize_flag(&args, "--bench-stress");

    let base_dir = app_data_dir();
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

    let settings = load_settings(&base_dir);
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustyPhotos")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([720.0, 480.0]),
        ..Default::default()
    };

    eframe::run_native(
        "RustyPhotos",
        native_options,
        Box::new(move |cc| {
            RustyPhotosApp::new(cc, base_dir, settings, rt, mock_count)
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
