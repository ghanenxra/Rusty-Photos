//! Disk-backed LRU thumbnail cache, EXIF/WIC/Media Foundation decoders, and bounded
//! priority worker pool.

pub mod cache;
pub mod decode;
pub mod pool;
pub mod windows_codecs;

pub use cache::{CacheStats, ThumbCache, ThumbError};
pub use decode::{decode_and_resize_to_jpeg, decode_bytes_to_rgba, DecodedImage};
pub use pool::{ThumbJob, ThumbPool, ThumbResult};
