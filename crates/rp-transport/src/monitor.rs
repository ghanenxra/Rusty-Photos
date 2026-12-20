//! Live USB arrival/removal watcher for WPD devices (phones/tablets).
//!
//! Uses Windows Configuration Manager (`CM_Register_Notification`) on `GUID_DEVINTERFACE_WPD`
//! so plug/unplug events arrive immediately without requiring a hidden Win32 window loop.

use tokio::sync::mpsc;

/// Event emitted when a WPD device arrives or is removed over USB.
#[derive(Debug, Clone)]
pub enum UsbDeviceChange {
    Arrived(String),
    Removed(String),
}

/// Handle keeping the USB notification registration alive until dropped.
#[derive(Debug)]
pub struct DeviceMonitorHandle {
    #[cfg(windows)]
    _inner: windows_impl::Registration,
    #[cfg(not(windows))]
    _inner: (),
}

/// Start monitoring live USB WPD arrival and removal events.
pub fn spawn_device_monitor() -> (
    mpsc::UnboundedReceiver<UsbDeviceChange>,
    DeviceMonitorHandle,
) {
    let (tx, rx) = mpsc::unbounded_channel();
    #[cfg(windows)]
    {
        let reg = windows_impl::register(tx);
        (rx, DeviceMonitorHandle { _inner: reg })
    }
    #[cfg(not(windows))]
    {
        let _ = tx;
        (rx, DeviceMonitorHandle { _inner: () })
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::c_void;
    use std::ptr;

    use tokio::sync::mpsc;
    use tracing::{info, warn};
    use windows::core::GUID;
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Register_Notification, CM_Unregister_Notification, CM_NOTIFY_ACTION,
        CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL, CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL,
        CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_0, CM_NOTIFY_FILTER_0_0,
        CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, CR_SUCCESS, HCMNOTIFICATION,
    };

    use super::UsbDeviceChange;

    /// Standard Windows Portable Devices interface GUID.
    const GUID_DEVINTERFACE_WPD: GUID = GUID::from_u128(0x6ac2_7878_a6fa_4155_ba85_f98f_491d_4f33);

    pub struct Registration {
        handle: HCMNOTIFICATION,
        ctx: *mut mpsc::UnboundedSender<UsbDeviceChange>,
    }

    impl std::fmt::Debug for Registration {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Registration")
                .field("active", &(!self.handle.is_invalid()))
                .finish()
        }
    }

    // SAFETY: `HCMNOTIFICATION` is an opaque OS handle released via `CM_Unregister_Notification`,
    // and `ctx` points to a leaked `Box<UnboundedSender<_>>` which is `Send + Sync`.
    unsafe impl Send for Registration {}
    unsafe impl Sync for Registration {}

    impl Drop for Registration {
        fn drop(&mut self) {
            if !self.handle.is_invalid() {
                unsafe {
                    let _ = CM_Unregister_Notification(self.handle);
                }
            }
            if !self.ctx.is_null() {
                unsafe {
                    drop(Box::from_raw(self.ctx));
                }
                self.ctx = ptr::null_mut();
            }
        }
    }

    unsafe extern "system" fn notify_cb(
        _notify: HCMNOTIFICATION,
        context: *const c_void,
        action: CM_NOTIFY_ACTION,
        event_data: *const CM_NOTIFY_EVENT_DATA,
        _event_data_size: u32,
    ) -> u32 {
        if context.is_null() || event_data.is_null() {
            return 0;
        }
        let sender = unsafe { &*(context as *const mpsc::UnboundedSender<UsbDeviceChange>) };
        let symbolic = unsafe {
            let start = (*event_data).u.DeviceInterface.SymbolicLink.as_ptr();
            let mut len = 0usize;
            while *start.add(len) != 0 && len < 1024 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(start, len))
        };

        if action == CM_NOTIFY_ACTION_DEVICEINTERFACEARRIVAL {
            let _ = sender.send(UsbDeviceChange::Arrived(symbolic));
        } else if action == CM_NOTIFY_ACTION_DEVICEINTERFACEREMOVAL {
            let _ = sender.send(UsbDeviceChange::Removed(symbolic));
        }
        0
    }

    pub fn register(tx: mpsc::UnboundedSender<UsbDeviceChange>) -> Registration {
        let ctx = Box::into_raw(Box::new(tx));
        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: 0,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            Reserved: 0,
            u: CM_NOTIFY_FILTER_0 {
                DeviceInterface: CM_NOTIFY_FILTER_0_0 {
                    ClassGuid: GUID_DEVINTERFACE_WPD,
                },
            },
        };
        let mut handle = HCMNOTIFICATION::default();
        let status = unsafe {
            CM_Register_Notification(
                &filter,
                Some(ctx as *const c_void),
                Some(notify_cb),
                &mut handle,
            )
        };
        if status == CR_SUCCESS {
            info!("Registered live WPD USB arrival/removal watcher");
            Registration { handle, ctx }
        } else {
            warn!(
                "CM_Register_Notification failed (status {:?}); falling back to manual refresh",
                status
            );
            unsafe {
                drop(Box::from_raw(ctx));
            }
            Registration {
                handle: HCMNOTIFICATION::default(),
                ctx: ptr::null_mut(),
            }
        }
    }
}
