//! O(log N) prefix-sum virtualized layout for date-grouped media grids.
//!
//! Computes section headers and item rows once whenever the item slice, viewport width, or tile
//! size changes. During rendering, binary search locates only the visible rows plus prefetch margin.

use std::ops::Range;

use chrono::{Local, TimeZone};
use rp_core::MediaSummary;

pub const HEADER_HEIGHT: f32 = 34.0;
pub const GRID_GAP: f32 = 6.0;

/// Single virtualized row (either a date section header or a horizontal slice of media tiles).
#[derive(Debug, Clone)]
pub enum LayoutRow {
    Header {
        label: String,
        count: usize,
        range: Range<usize>,
        y: f32,
        height: f32,
    },
    Items {
        range: Range<usize>,
        y: f32,
        height: f32,
    },
}

impl LayoutRow {
    pub fn y(&self) -> f32 {
        match self {
            Self::Header { y, .. } | Self::Items { y, .. } => *y,
        }
    }

    pub fn bottom(&self) -> f32 {
        match self {
            Self::Header { y, height, .. } | Self::Items { y, height, .. } => y + height,
        }
    }
}

/// Cached virtualized layout table for the active gallery view.
#[derive(Debug, Clone, Default)]
pub struct GridLayout {
    pub rows: Vec<LayoutRow>,
    pub total_height: f32,
    pub columns: usize,
    pub tile_size: f32,
    pub cached_width: f32,
    pub cached_count: usize,
}

impl GridLayout {
    /// Rebuild row descriptors when width, tile size, or item count changed.
    pub fn rebuild(&mut self, items: &[MediaSummary], viewport_width: f32, desired_tile: f32) {
        let usable_w = viewport_width.max(120.0);
        let tile = desired_tile.clamp(84.0, 320.0);
        let columns = (((usable_w + GRID_GAP) / (tile + GRID_GAP)).floor() as usize).max(1);
        let actual_tile = ((usable_w - (columns.saturating_sub(1) as f32) * GRID_GAP)
            / (columns as f32))
            .max(64.0);

        self.rows.clear();
        self.columns = columns;
        self.tile_size = actual_tile;
        self.cached_width = viewport_width;
        self.cached_count = items.len();

        let mut y = 8.0f32;
        let mut idx = 0usize;
        while idx < items.len() {
            let bucket = day_bucket_key(items[idx].effective_ts);
            let start = idx;
            while idx < items.len() && day_bucket_key(items[idx].effective_ts) == bucket {
                idx += 1;
            }
            let count = idx - start;
            self.rows.push(LayoutRow::Header {
                label: format_day_label(bucket),
                count,
                range: start..idx,
                y,
                height: HEADER_HEIGHT,
            });
            y += HEADER_HEIGHT;

            let mut row_start = start;
            while row_start < idx {
                let row_end = (row_start + columns).min(idx);
                self.rows.push(LayoutRow::Items {
                    range: row_start..row_end,
                    y,
                    height: actual_tile,
                });
                y += actual_tile + GRID_GAP;
                row_start = row_end;
            }
            y += 10.0;
        }
        self.total_height = y.max(1.0);
    }

    /// Return the slice of row indices intersecting `[scroll_y, scroll_y + view_height]` plus margin.
    pub fn visible_row_range(
        &self,
        scroll_y: f32,
        view_height: f32,
        margin_rows: usize,
    ) -> Range<usize> {
        if self.rows.is_empty() {
            return 0..0;
        }
        let first = self
            .rows
            .partition_point(|row| row.bottom() < scroll_y)
            .saturating_sub(margin_rows);
        let bottom_edge = scroll_y + view_height.max(1.0);
        let last = (self.rows.partition_point(|row| row.y() <= bottom_edge) + margin_rows)
            .min(self.rows.len());
        first..last
    }
}

/// Convert Unix seconds into a local `YYYYMMDD` integer key (zero allocations per item).
pub fn day_bucket_key(unix_secs: i64) -> i32 {
    if let Some(dt) = Local.timestamp_opt(unix_secs, 0).single() {
        use chrono::Datelike;
        dt.year() * 10_000 + (dt.month() as i32) * 100 + (dt.day() as i32)
    } else {
        0
    }
}

fn format_day_label(bucket: i32) -> String {
    if bucket == 0 {
        return "Unknown date".to_string();
    }
    let year = bucket / 10_000;
    let month = ((bucket / 100) % 100).clamp(1, 12);
    let day = (bucket % 100).clamp(1, 31);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!("{} {}, {}", MONTHS[(month - 1) as usize], day, year)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_core::{MediaKind, ThumbState};
    use std::sync::Arc;

    fn dummy_items(n: usize) -> Vec<MediaSummary> {
        (0..n)
            .map(|i| MediaSummary {
                id: i as i64,
                album_id: 1,
                effective_ts: 1_766_000_000 - (i as i64) * 3_600,
                size: 1000,
                width: 100,
                height: 100,
                duration_ms: 0,
                kind: MediaKind::Photo,
                thumb_state: ThumbState::Pending,
                is_favorite: false,
                hash: Arc::from("h"),
                filename: Arc::from("f.jpg"),
                remote_id: Arc::from("r"),
                path: Arc::from("p"),
            })
            .collect()
    }

    #[test]
    fn builds_and_queries_100k_item_grid_layout() {
        let items = dummy_items(100_000);
        let mut layout = GridLayout::default();
        layout.rebuild(&items, 1200.0, 160.0);
        assert!(layout.columns >= 6);
        assert!(layout.total_height > 0.0);
        let visible = layout.visible_row_range(50_000.0, 900.0, 1);
        assert!(!visible.is_empty());
        assert!(visible.len() < 40);
        let first_header = layout.rows.iter().find_map(|r| match r {
            LayoutRow::Header { count, range, .. } => Some((*count, range.clone())),
            LayoutRow::Items { .. } => None,
        });
        let (count, range) = first_header.expect("header present");
        assert_eq!(range.start, 0);
        assert_eq!(range.len(), count);
    }
}
