//! Read-only device transports implementing [`rp_core::DeviceTransport`].
//!
//! Includes:
//! - Windows Portable Devices (WPD/MTP) for Android and iPhone DCIM access
//! - Optional read-only ADB CLI transport
//! - iPhone wrapper documenting USB/DCIM limits
//! - Live USB arrival/removal watcher
//! - Synthetic `MockTransport` (including 100,000-item stress generation)
//! - Compiling `NetworkTransport` stub for future LAN/Wi-Fi mode (M8)

pub mod adb;
pub mod ios_afc;
pub mod mock;
pub mod monitor;
pub mod mtp_wpd;
pub mod network;

pub use adb::{adb_available, list_adb_devices, AdbTransport};
pub use ios_afc::IosTransport;
pub use mock::MockTransport;
pub use monitor::{spawn_device_monitor, UsbDeviceChange};
pub use mtp_wpd::{enumerate_wpd_devices, DiscoveredDevice, WpdTransport};
pub use network::NetworkTransport;
