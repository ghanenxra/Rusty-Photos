//! SQLite WAL media index, EXIF metadata/thumbnail header parsing, and incremental scanner.

pub mod db;
pub mod exif_date;
pub mod scanner;

pub use db::{CachedDevice, ExistingRow, IndexDb, IndexError};
pub use exif_date::{parse_exif_header, ExifHeaderInfo};
pub use scanner::{compute_diff, run_index_scan, ScanDiff, ScanOptions};
