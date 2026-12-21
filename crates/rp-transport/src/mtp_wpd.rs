//! Read-only Windows Portable Devices (WPD/MTP) transport for Android phones and iPhones.
//!
//! All COM operations for a session execute on a dedicated single-threaded apartment (STA) worker
//! thread, preventing cross-thread marshaling stalls observed on some vendor MTP stacks.
//! Only read-only access (`STGM_READ`) is ever requested.

use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use futures_util::stream;
use rp_core::{
    DeviceEvent, DeviceId, DeviceInfo, DeviceKind, DeviceState, DeviceTransport, RemoteEntry,
    RemoteId, TransportError,
};
use tokio::io::AsyncRead;
use tokio::sync::mpsc;

/// Connected WPD device discovered during enumeration.
#[derive(Debug, Clone)]
pub struct DiscoveredDevice {
    pub wpd_id: String,
    pub name: String,
    pub manufacturer: String,
    pub kind: DeviceKind,
}

/// Enumerate currently attached WPD devices (Android MTP and iPhone via Apple drivers).
pub fn enumerate_wpd_devices() -> Result<Vec<DiscoveredDevice>, TransportError> {
    #[cfg(windows)]
    {
        windows_wpd::enumerate_devices()
    }
    #[cfg(not(windows))]
    {
        Ok(Vec::new())
    }
}

/// Read-only WPD transport targeting one connected device identifier.
#[derive(Debug, Clone)]
pub struct WpdTransport {
    wpd_id: String,
    display_name: String,
    kind: DeviceKind,
    #[cfg(windows)]
    worker: Arc<windows_wpd::WpdWorker>,
}

impl WpdTransport {
    pub fn new(
        wpd_id: impl Into<String>,
        display_name: impl Into<String>,
        kind: DeviceKind,
    ) -> Self {
        let wpd_id = wpd_id.into();
        let display_name = display_name.into();
        Self {
            #[cfg(windows)]
            worker: Arc::new(windows_wpd::WpdWorker::spawn(wpd_id.clone())),
            wpd_id,
            display_name,
            kind,
        }
    }

    pub fn wpd_id(&self) -> &str {
        &self.wpd_id
    }
}

#[async_trait]
impl DeviceTransport for WpdTransport {
    async fn connect(&self) -> Result<DeviceInfo, TransportError> {
        #[cfg(windows)]
        {
            let kind = self.worker.connect().await?;
            let effective_kind = if self.kind == DeviceKind::Unknown {
                kind
            } else {
                self.kind
            };
            Ok(DeviceInfo {
                id: DeviceId(format!("wpd:{}", self.wpd_id)),
                name: self.display_name.clone(),
                kind: effective_kind,
                transport_name: "wpd".to_string(),
                supports_favorites: false,
                read_only_note: "Read-only WPD/MTP session (STGM_READ only).".to_string(),
            })
        }
        #[cfg(not(windows))]
        {
            Err(TransportError::Unsupported(
                "WPD is only available on Windows".to_string(),
            ))
        }
    }

    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>> {
        #[cfg(windows)]
        {
            let (tx, rx) = mpsc::channel::<Result<RemoteEntry, TransportError>>(256);
            self.worker.start_listing(tx);
            Box::pin(stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|item| (item, rx))
            }))
        }
        #[cfg(not(windows))]
        {
            Box::pin(stream::once(async {
                Err(TransportError::Unsupported(
                    "WPD is only available on Windows".to_string(),
                ))
            }))
        }
    }

    async fn read_thumbnail(&self, id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError> {
        #[cfg(windows)]
        {
            self.worker.read_thumbnail(id.0.clone()).await
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(TransportError::Unsupported(
                "WPD is only available on Windows".to_string(),
            ))
        }
    }

    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError> {
        #[cfg(windows)]
        {
            self.worker.read_range(id.0.clone(), range).await
        }
        #[cfg(not(windows))]
        {
            let _ = (id, range);
            Err(TransportError::Unsupported(
                "WPD is only available on Windows".to_string(),
            ))
        }
    }

    async fn open_stream(
        &self,
        id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError> {
        #[cfg(windows)]
        {
            let (reader, writer) = tokio::io::duplex(256 * 1024);
            self.worker.stream_to(id.0.clone(), writer).await?;
            Ok(Box::new(reader))
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(TransportError::Unsupported(
                "WPD is only available on Windows".to_string(),
            ))
        }
    }

    fn events(&self) -> BoxStream<'static, DeviceEvent> {
        Box::pin(stream::once(async {
            DeviceEvent::StateChanged(DeviceState::Ready)
        }))
    }

    async fn delete_media(&self, id: &RemoteId) -> Result<(), TransportError> {
        #[cfg(windows)]
        {
            self.worker.delete_object(id.0.clone()).await
        }
        #[cfg(not(windows))]
        {
            let _ = id;
            Err(TransportError::Unsupported(
                "WPD is only available on Windows".to_string(),
            ))
        }
    }
}

#[cfg(windows)]
mod windows_wpd {
    use std::collections::VecDeque;
    use std::ops::Range;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::thread;

    use bytes::Bytes;
    use rp_core::format::classify_media;
    use rp_core::{DeviceKind, RemoteEntry, RemoteId, TransportError};
    use tokio::io::{AsyncWriteExt, DuplexStream};
    use tokio::sync::{mpsc, oneshot};
    use tracing::{debug, info, warn};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Devices::PortableDevices::{
        IPortableDevice, IPortableDeviceContent, IPortableDeviceKeyCollection,
        IPortableDeviceManager, IPortableDevicePropVariantCollection, IPortableDeviceProperties,
        IPortableDeviceResources, IPortableDeviceValues, PortableDeviceFTM,
        PortableDeviceKeyCollection, PortableDeviceManager, PortableDevicePropVariantCollection,
        PortableDeviceValues, PORTABLE_DEVICE_DELETE_NO_RECURSION, WPD_CLIENT_DESIRED_ACCESS,
        WPD_CLIENT_MAJOR_VERSION, WPD_CLIENT_MINOR_VERSION, WPD_CLIENT_NAME, WPD_CLIENT_REVISION,
        WPD_CONTENT_TYPE_FOLDER, WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT, WPD_MEDIA_DURATION,
        WPD_MEDIA_HEIGHT, WPD_MEDIA_WIDTH, WPD_OBJECT_CONTENT_TYPE, WPD_OBJECT_DATE_AUTHORED,
        WPD_OBJECT_DATE_MODIFIED, WPD_OBJECT_ID, WPD_OBJECT_ISHIDDEN, WPD_OBJECT_NAME,
        WPD_OBJECT_ORIGINAL_FILE_NAME, WPD_OBJECT_SIZE, WPD_RESOURCE_DEFAULT,
        WPD_RESOURCE_THUMBNAIL,
    };
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, PROPERTYKEY};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IStream,
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ, STREAM_SEEK_SET,
    };

    use super::DiscoveredDevice;

    const WPD_DEVICE_OBJECT_ID: &str = "DEVICE";
    const SKIP_DIRS: &[&str] = &[
        ".thumbnails",
        ".statuses",
        ".trash",
        ".trashed",
        "whatsapp stickers",
        "whatsapp backup excluded stickers",
    ];

    struct CommandQueue {
        high: VecDeque<Command>,
        normal: VecDeque<Command>,
        closed: bool,
    }

    #[derive(Debug)]
    pub struct WpdWorker {
        queue: Arc<(Mutex<CommandQueue>, Condvar)>,
        shutdown: Arc<AtomicBool>,
    }

    impl std::fmt::Debug for CommandQueue {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("CommandQueue")
                .field("high", &self.high.len())
                .field("normal", &self.normal.len())
                .field("closed", &self.closed)
                .finish()
        }
    }

    enum Command {
        Connect {
            reply: oneshot::Sender<Result<DeviceKind, TransportError>>,
        },
        ListMedia {
            out: mpsc::Sender<Result<RemoteEntry, TransportError>>,
        },
        ReadThumbnail {
            object_id: String,
            reply: oneshot::Sender<Result<Option<Vec<u8>>, TransportError>>,
        },
        ReadRange {
            object_id: String,
            range: Range<u64>,
            reply: oneshot::Sender<Result<Bytes, TransportError>>,
        },
        StreamObject {
            object_id: String,
            writer: DuplexStream,
            started: oneshot::Sender<Result<(), TransportError>>,
        },
        DeleteObject {
            object_id: String,
            reply: oneshot::Sender<Result<(), TransportError>>,
        },
    }

    impl WpdWorker {
        pub fn spawn(wpd_id: String) -> Self {
            let queue = Arc::new((
                Mutex::new(CommandQueue {
                    high: VecDeque::new(),
                    normal: VecDeque::new(),
                    closed: false,
                }),
                Condvar::new(),
            ));
            let shutdown = Arc::new(AtomicBool::new(false));
            let q = Arc::clone(&queue);
            let sd = Arc::clone(&shutdown);
            thread::Builder::new()
                .name("rp-wpd-sta".to_string())
                .spawn(move || run_sta_loop(wpd_id, q, sd))
                .expect("spawn WPD STA thread");
            Self { queue, shutdown }
        }

        fn send_normal(&self, cmd: Command) -> Result<(), TransportError> {
            let (lock, cvar) = &*self.queue;
            let mut q = lock.lock().map_err(|_| TransportError::Disconnected)?;
            if q.closed {
                return Err(TransportError::Disconnected);
            }
            q.normal.push_back(cmd);
            cvar.notify_one();
            Ok(())
        }

        fn send_high(&self, cmd: Command) -> Result<(), TransportError> {
            let (lock, cvar) = &*self.queue;
            let mut q = lock.lock().map_err(|_| TransportError::Disconnected)?;
            if q.closed {
                return Err(TransportError::Disconnected);
            }
            q.high.push_back(cmd);
            cvar.notify_one();
            Ok(())
        }

        pub async fn connect(&self) -> Result<DeviceKind, TransportError> {
            let (reply, rx) = oneshot::channel();
            self.send_high(Command::Connect { reply })?;
            rx.await.map_err(|_| TransportError::Disconnected)?
        }

        pub fn start_listing(&self, out: mpsc::Sender<Result<RemoteEntry, TransportError>>) {
            let _ = self.send_normal(Command::ListMedia { out });
        }

        pub async fn read_thumbnail(
            &self,
            object_id: String,
        ) -> Result<Option<Vec<u8>>, TransportError> {
            let (reply, rx) = oneshot::channel();
            self.send_normal(Command::ReadThumbnail { object_id, reply })?;
            rx.await.map_err(|_| TransportError::Disconnected)?
        }

        pub async fn read_range(
            &self,
            object_id: String,
            range: Range<u64>,
        ) -> Result<Bytes, TransportError> {
            let (reply, rx) = oneshot::channel();
            self.send_normal(Command::ReadRange {
                object_id,
                range,
                reply,
            })?;
            rx.await.map_err(|_| TransportError::Disconnected)?
        }

        pub async fn stream_to(
            &self,
            object_id: String,
            writer: DuplexStream,
        ) -> Result<(), TransportError> {
            let (started, rx) = oneshot::channel();
            self.send_high(Command::StreamObject {
                object_id,
                writer,
                started,
            })?;
            rx.await.map_err(|_| TransportError::Disconnected)?
        }

        pub async fn delete_object(&self, object_id: String) -> Result<(), TransportError> {
            let (reply, rx) = oneshot::channel();
            self.send_high(Command::DeleteObject { object_id, reply })?;
            rx.await.map_err(|_| TransportError::Disconnected)?
        }
    }

    impl Drop for WpdWorker {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Relaxed);
            let (lock, cvar) = &*self.queue;
            if let Ok(mut q) = lock.lock() {
                q.closed = true;
                q.high.clear();
                q.normal.clear();
                cvar.notify_all();
            }
        }
    }

    struct ComGuard;
    impl ComGuard {
        fn init_sta() -> Self {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            Self
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    struct Session {
        _device: IPortableDevice,
        content: IPortableDeviceContent,
        properties: IPortableDeviceProperties,
        resources: IPortableDeviceResources,
        read_keys: IPortableDeviceKeyCollection,
        kind: DeviceKind,
    }

    pub fn enumerate_devices() -> Result<Vec<DiscoveredDevice>, TransportError> {
        let _com = ComGuard::init_sta();
        unsafe {
            let mgr: IPortableDeviceManager =
                CoCreateInstance(&PortableDeviceManager, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("WPD manager init: {e}")))?;

            let mut count: u32 = 0;
            mgr.GetDevices(std::ptr::null_mut(), &mut count)
                .map_err(|e| TransportError::Backend(format!("WPD GetDevices count: {e}")))?;
            if count == 0 {
                return Ok(Vec::new());
            }

            let mut raw_ids = vec![PWSTR::null(); count as usize];
            mgr.GetDevices(raw_ids.as_mut_ptr(), &mut count)
                .map_err(|e| TransportError::Backend(format!("WPD GetDevices list: {e}")))?;

            let mut out = Vec::with_capacity(count as usize);
            for raw in raw_ids.into_iter().take(count as usize) {
                if raw.is_null() {
                    continue;
                }
                let wpd_id = pwstr_to_string(raw);
                let name = query_mgr_string(&mgr, raw, MgrString::FriendlyName)
                    .or_else(|| query_mgr_string(&mgr, raw, MgrString::Description))
                    .unwrap_or_else(|| "USB Phone".to_string());
                let manufacturer =
                    query_mgr_string(&mgr, raw, MgrString::Manufacturer).unwrap_or_default();
                let kind = classify_device(&wpd_id, &name, &manufacturer);
                CoTaskMemFree(Some(raw.0 as *const _));
                out.push(DiscoveredDevice {
                    wpd_id,
                    name,
                    manufacturer,
                    kind,
                });
            }
            Ok(out)
        }
    }

    enum MgrString {
        FriendlyName,
        Manufacturer,
        Description,
    }

    unsafe fn query_mgr_string(
        mgr: &IPortableDeviceManager,
        id: PWSTR,
        which: MgrString,
    ) -> Option<String> {
        let mut len: u32 = 0;
        let res = unsafe {
            match which {
                MgrString::FriendlyName => mgr.GetDeviceFriendlyName(id, PWSTR::null(), &mut len),
                MgrString::Manufacturer => mgr.GetDeviceManufacturer(id, PWSTR::null(), &mut len),
                MgrString::Description => mgr.GetDeviceDescription(id, PWSTR::null(), &mut len),
            }
        };
        if res.is_err() || len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let ptr = PWSTR(buf.as_mut_ptr());
        let res2 = unsafe {
            match which {
                MgrString::FriendlyName => mgr.GetDeviceFriendlyName(id, ptr, &mut len),
                MgrString::Manufacturer => mgr.GetDeviceManufacturer(id, ptr, &mut len),
                MgrString::Description => mgr.GetDeviceDescription(id, ptr, &mut len),
            }
        };
        if res2.is_err() {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn classify_device(wpd_id: &str, name: &str, manufacturer: &str) -> DeviceKind {
        let combined = format!("{wpd_id} {name} {manufacturer}").to_ascii_lowercase();
        if combined.contains("apple")
            || combined.contains("iphone")
            || combined.contains("ipad")
            || combined.contains("vid_05ac")
        {
            DeviceKind::Iphone
        } else if combined.contains("android")
            || combined.contains("mtp")
            || combined.contains("pixel")
            || combined.contains("samsung")
            || combined.contains("xiaomi")
            || combined.contains("redmi")
            || combined.contains("oneplus")
            || combined.contains("oppo")
            || combined.contains("vivo")
            || combined.contains("realme")
            || combined.contains("motorola")
            || combined.contains("nothing")
        {
            DeviceKind::Android
        } else {
            DeviceKind::Unknown
        }
    }

    fn run_sta_loop(
        wpd_id: String,
        queue: Arc<(Mutex<CommandQueue>, Condvar)>,
        shutdown: Arc<AtomicBool>,
    ) {
        let _com = ComGuard::init_sta();
        let stream_rt = tokio::runtime::Builder::new_current_thread().build().ok();
        let mut session: Option<Session> = None;

        loop {
            let cmd = {
                let (lock, cvar) = &*queue;
                let Ok(mut q) = lock.lock() else {
                    break;
                };
                while q.high.is_empty() && q.normal.is_empty() && !q.closed {
                    let Ok(guard) = cvar.wait(q) else {
                        return;
                    };
                    q = guard;
                }
                if q.closed && q.high.is_empty() && q.normal.is_empty() {
                    break;
                }
                if let Some(hi) = q.high.pop_front() {
                    hi
                } else if let Some(lo) = q.normal.pop_front() {
                    lo
                } else {
                    continue;
                }
            };

            execute_command(
                cmd,
                &wpd_id,
                &mut session,
                &queue,
                &shutdown,
                stream_rt.as_ref(),
            );
        }
    }

    fn drain_high_priority(
        wpd_id: &str,
        session: &mut Option<Session>,
        queue: &Arc<(Mutex<CommandQueue>, Condvar)>,
        shutdown: &Arc<AtomicBool>,
        stream_rt: Option<&tokio::runtime::Runtime>,
    ) {
        loop {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            let next = {
                let (lock, _) = &**queue;
                lock.lock().ok().and_then(|mut q| q.high.pop_front())
            };
            let Some(cmd) = next else {
                break;
            };
            execute_command(cmd, wpd_id, session, queue, shutdown, stream_rt);
        }
    }

    fn execute_command(
        cmd: Command,
        wpd_id: &str,
        session: &mut Option<Session>,
        queue: &Arc<(Mutex<CommandQueue>, Condvar)>,
        shutdown: &Arc<AtomicBool>,
        stream_rt: Option<&tokio::runtime::Runtime>,
    ) {
        match cmd {
            Command::Connect { reply } => {
                let res = open_session(wpd_id);
                match res {
                    Ok(s) => {
                        let kind = s.kind;
                        *session = Some(s);
                        let _ = reply.send(Ok(kind));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Command::ListMedia { out } => {
                let Some(sess_ref) = session.as_ref() else {
                    let _ = out.blocking_send(Err(TransportError::Disconnected));
                    return;
                };
                let scan_clone = Session {
                    _device: sess_ref._device.clone(),
                    content: sess_ref.content.clone(),
                    properties: sess_ref.properties.clone(),
                    resources: sess_ref.resources.clone(),
                    read_keys: sess_ref.read_keys.clone(),
                    kind: sess_ref.kind,
                };
                if let Err(e) = enumerate_all_media(
                    &scan_clone,
                    wpd_id,
                    session,
                    queue,
                    shutdown,
                    stream_rt,
                    &out,
                ) {
                    let _ = out.blocking_send(Err(e));
                }
            }
            Command::ReadThumbnail { object_id, reply } => {
                let res = match session.as_ref() {
                    Some(sess) => read_object_thumbnail(sess, &object_id, shutdown),
                    None => Err(TransportError::Disconnected),
                };
                let _ = reply.send(res);
            }
            Command::ReadRange {
                object_id,
                range,
                reply,
            } => {
                let res = match session.as_ref() {
                    Some(sess) => read_object_range(sess, &object_id, range, shutdown),
                    None => Err(TransportError::Disconnected),
                };
                let _ = reply.send(res);
            }
            Command::StreamObject {
                object_id,
                mut writer,
                started,
            } => {
                let Some(sess) = session.as_ref() else {
                    let _ = started.send(Err(TransportError::Disconnected));
                    return;
                };
                let opened = open_default_stream(sess, &object_id);
                match opened {
                    Ok((stream, optimal)) => {
                        let _ = started.send(Ok(()));
                        if let Some(rt) = stream_rt {
                            pump_stream(stream, optimal, &mut writer, rt, shutdown);
                        }
                    }
                    Err(e) => {
                        let _ = started.send(Err(e));
                    }
                }
            }
            Command::DeleteObject { object_id, reply } => {
                let res = delete_object_permanently(wpd_id, &object_id);
                let _ = reply.send(res);
            }
        }
    }

    // Dedicated, short-lived write-enabled WPD session invoked ONLY after explicit Recycle Bin confirmation.
    fn delete_object_permanently(wpd_id: &str, object_id: &str) -> Result<(), TransportError> {
        unsafe {
            let client: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("delete client info: {e}")))?;
            let app_name = to_wide("RustyPhotos");
            let _ = client.SetStringValue(&WPD_CLIENT_NAME, PCWSTR(app_name.as_ptr()));
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1);
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 2);
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0);
            let _ = client.SetUnsignedIntegerValue(
                &WPD_CLIENT_DESIRED_ACCESS,
                GENERIC_READ.0 | GENERIC_WRITE.0,
            );

            let device: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("PortableDeviceFTM: {e}")))?;
            let wide_id = to_wide(wpd_id);
            device
                .Open(PCWSTR(wide_id.as_ptr()), &client)
                .map_err(map_hresult_to_transport)?;

            let content = device
                .Content()
                .map_err(|e| TransportError::Backend(format!("delete content: {e}")))?;
            let holder: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("delete holder: {e}")))?;
            let wide_obj = to_wide(object_id);
            holder
                .SetStringValue(&WPD_OBJECT_ID, PCWSTR(wide_obj.as_ptr()))
                .map_err(|e| TransportError::Backend(format!("delete object id: {e}")))?;
            let pv = holder
                .GetValue(&WPD_OBJECT_ID)
                .map_err(|e| TransportError::Backend(format!("delete propvariant: {e}")))?;

            let ids: IPortableDevicePropVariantCollection = CoCreateInstance(
                &PortableDevicePropVariantCollection,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .map_err(|e| TransportError::Backend(format!("delete collection: {e}")))?;
            ids.Add(&pv)
                .map_err(|e| TransportError::Backend(format!("delete collection add: {e}")))?;

            content
                .Delete(
                    PORTABLE_DEVICE_DELETE_NO_RECURSION.0 as u32,
                    &ids,
                    std::ptr::null_mut(),
                )
                .map_err(map_hresult_to_transport)?;
            info!("Deleted object permanently from phone via Recycle Bin confirmation");
            Ok(())
        }
    }

    fn open_session(wpd_id: &str) -> Result<Session, TransportError> {
        unsafe {
            let client: IPortableDeviceValues =
                CoCreateInstance(&PortableDeviceValues, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("client info: {e}")))?;
            let app_name = to_wide("RustyPhotos");
            let _ = client.SetStringValue(&WPD_CLIENT_NAME, PCWSTR(app_name.as_ptr()));
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_MAJOR_VERSION, 1);
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_MINOR_VERSION, 2);
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_REVISION, 0);
            // Enforce read-only access at the Windows Portable Devices boundary.
            // Note: WPD_CLIENT_DESIRED_ACCESS takes Win32 GENERIC_* flags (not STGM_READ = 0).
            let _ = client.SetUnsignedIntegerValue(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ.0);

            let device: IPortableDevice =
                CoCreateInstance(&PortableDeviceFTM, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("PortableDeviceFTM: {e}")))?;
            let wide_id = to_wide(wpd_id);
            device
                .Open(PCWSTR(wide_id.as_ptr()), &client)
                .map_err(map_hresult_to_transport)?;

            let content = device
                .Content()
                .map_err(|e| TransportError::Backend(format!("device content: {e}")))?;
            let properties = content
                .Properties()
                .map_err(|e| TransportError::Backend(format!("content properties: {e}")))?;
            let resources = content
                .Transfer()
                .map_err(|e| TransportError::Backend(format!("content transfer: {e}")))?;

            let read_keys: IPortableDeviceKeyCollection =
                CoCreateInstance(&PortableDeviceKeyCollection, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| TransportError::Backend(format!("key collection: {e}")))?;
            for key in [
                &WPD_OBJECT_NAME,
                &WPD_OBJECT_ORIGINAL_FILE_NAME,
                &WPD_OBJECT_CONTENT_TYPE,
                &WPD_OBJECT_SIZE,
                &WPD_OBJECT_DATE_MODIFIED,
                &WPD_OBJECT_DATE_AUTHORED,
                &WPD_MEDIA_WIDTH,
                &WPD_MEDIA_HEIGHT,
                &WPD_MEDIA_DURATION,
                &WPD_OBJECT_ISHIDDEN,
            ] {
                let _ = read_keys.Add(key);
            }

            let kind = classify_device(wpd_id, "", "");
            info!("Opened read-only WPD session on {wpd_id}");
            Ok(Session {
                _device: device,
                content,
                properties,
                resources,
                read_keys,
                kind,
            })
        }
    }

    fn enumerate_all_media(
        sess: &Session,
        wpd_id: &str,
        live_session: &mut Option<Session>,
        queue: &Arc<(Mutex<CommandQueue>, Condvar)>,
        shutdown: &Arc<AtomicBool>,
        stream_rt: Option<&tokio::runtime::Runtime>,
        out: &mpsc::Sender<Result<RemoteEntry, TransportError>>,
    ) -> Result<(), TransportError> {
        let mut queue_dirs = VecDeque::new();
        queue_dirs.push_back((WPD_DEVICE_OBJECT_ID.to_string(), String::new()));

        let mut discovered = 0u64;
        let mut skipped_hidden = 0u64;
        let mut skipped_dirs = 0u64;
        let mut skipped_unsupported = 0u64;
        while let Some((parent_id, parent_path)) = queue_dirs.pop_front() {
            if out.is_closed() || shutdown.load(Ordering::Relaxed) {
                break;
            }
            drain_high_priority(wpd_id, live_session, queue, shutdown, stream_rt);
            let wide_parent = to_wide(&parent_id);
            let enum_ids = match unsafe {
                sess.content
                    .EnumObjects(0, PCWSTR(wide_parent.as_ptr()), None)
            } {
                Ok(e) => e,
                Err(e) => {
                    let mapped = map_hresult_to_transport(e);
                    if mapped.is_disconnect() || mapped.is_user_action_required() {
                        return Err(mapped);
                    }
                    debug!("Skipping unreadable WPD container {parent_path}: {mapped}");
                    continue;
                }
            };

            let mut batch = [PWSTR::null(); 64];
            loop {
                if out.is_closed() || shutdown.load(Ordering::Relaxed) {
                    return Ok(());
                }
                drain_high_priority(wpd_id, live_session, queue, shutdown, stream_rt);
                let mut fetched: u32 = 0;
                let hr = unsafe { enum_ids.Next(&mut batch, &mut fetched) };
                if fetched == 0 {
                    if hr.is_err() {
                        let mapped = map_hresult_to_transport(windows::core::Error::from(hr));
                        if mapped.is_disconnect() {
                            return Err(mapped);
                        }
                    }
                    break;
                }

                for raw in batch.iter().take(fetched as usize) {
                    if raw.is_null() {
                        continue;
                    }
                    let obj_id = unsafe { pwstr_to_string(*raw) };
                    unsafe {
                        CoTaskMemFree(Some(raw.0 as *const _));
                    }

                    if let Some(item) = inspect_object(
                        sess,
                        &obj_id,
                        &parent_path,
                        &mut queue_dirs,
                        &mut skipped_hidden,
                        &mut skipped_dirs,
                        &mut skipped_unsupported,
                    ) {
                        discovered += 1;
                        if out.blocking_send(Ok(item)).is_err() {
                            return Ok(());
                        }
                    }
                }
                if hr.is_err() || hr.0 == 1 {
                    break;
                }
            }
        }

        info!(
            discovered,
            skipped_hidden, skipped_dirs, skipped_unsupported, "WPD enumeration finished"
        );
        if discovered == 0 {
            debug!(
                "WPD scan completed with 0 media items (phone may be locked or in charging mode)"
            );
        }
        Ok(())
    }

    fn inspect_object(
        sess: &Session,
        obj_id: &str,
        parent_path: &str,
        queue: &mut VecDeque<(String, String)>,
        skipped_hidden: &mut u64,
        skipped_dirs: &mut u64,
        skipped_unsupported: &mut u64,
    ) -> Option<RemoteEntry> {
        let wide_id = to_wide(obj_id);
        let vals = unsafe {
            sess.properties
                .GetValues(PCWSTR(wide_id.as_ptr()), &sess.read_keys)
        }
        .ok()?;

        let hidden = unsafe { vals.GetBoolValue(&WPD_OBJECT_ISHIDDEN).ok() }
            .map(|b| b.as_bool())
            .unwrap_or(false);
        if hidden {
            *skipped_hidden += 1;
            return None;
        }

        let name = get_string_prop(&vals, &WPD_OBJECT_ORIGINAL_FILE_NAME)
            .or_else(|| get_string_prop(&vals, &WPD_OBJECT_NAME))
            .unwrap_or_else(|| obj_id.to_string());
        let content_type = unsafe { vals.GetGuidValue(&WPD_OBJECT_CONTENT_TYPE).ok() };
        let is_container = matches!(
            content_type,
            Some(g) if g == WPD_CONTENT_TYPE_FOLDER || g == WPD_CONTENT_TYPE_FUNCTIONAL_OBJECT
        );

        let full_path = if parent_path.is_empty() {
            name.clone()
        } else {
            format!("{parent_path}/{name}")
        };

        if is_container {
            let lower = name.to_ascii_lowercase();
            let parent_lower = parent_path.to_ascii_lowercase();
            let skip_private_android =
                parent_lower.ends_with("/android") && (lower == "data" || lower == "obb");
            if !skip_private_android
                && !lower.starts_with('.')
                && !SKIP_DIRS.contains(&lower.as_str())
            {
                queue.push_back((obj_id.to_string(), full_path));
            } else {
                *skipped_dirs += 1;
            }
            return None;
        }

        let Some(fmt) = classify_media(&name, None) else {
            *skipped_unsupported += 1;
            return None;
        };
        let size = unsafe {
            vals.GetUnsignedLargeIntegerValue(&WPD_OBJECT_SIZE)
                .unwrap_or(0)
        };
        let modified_at = get_date_prop(&vals, &WPD_OBJECT_DATE_MODIFIED).unwrap_or(0);
        let taken_at = get_date_prop(&vals, &WPD_OBJECT_DATE_AUTHORED);
        let width =
            unsafe { vals.GetUnsignedIntegerValue(&WPD_MEDIA_WIDTH).ok() }.filter(|&w| w > 0);
        let height =
            unsafe { vals.GetUnsignedIntegerValue(&WPD_MEDIA_HEIGHT).ok() }.filter(|&h| h > 0);
        let duration_ms = unsafe { vals.GetUnsignedLargeIntegerValue(&WPD_MEDIA_DURATION).ok() }
            .map(|ms| ms.min(u64::from(u32::MAX)) as u32)
            .filter(|&d| d > 0);

        Some(RemoteEntry {
            remote_id: RemoteId(obj_id.to_string()),
            path: full_path,
            filename: name,
            mime_type: None,
            kind: fmt.kind(),
            size,
            modified_at,
            taken_at,
            width,
            height,
            duration_ms,
            is_favorite: false,
        })
    }

    fn read_object_thumbnail(
        sess: &Session,
        object_id: &str,
        shutdown: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, TransportError> {
        let wide_id = to_wide(object_id);
        let mut optimal: u32 = 0;
        let mut out_stream: Option<IStream> = None;
        let stream_res = unsafe {
            sess.resources.GetStream(
                PCWSTR(wide_id.as_ptr()),
                &WPD_RESOURCE_THUMBNAIL,
                STGM_READ.0,
                &mut optimal,
                &mut out_stream,
            )
        };
        if let Err(e) = stream_res {
            let mapped = map_hresult_to_transport(e);
            if mapped.is_disconnect() {
                return Err(mapped);
            }
            return Ok(None);
        }
        let Some(stream) = out_stream else {
            return Ok(None);
        };
        let bytes = read_istream_all(
            &stream,
            optimal.clamp(16 * 1024, 256 * 1024) as usize,
            shutdown,
        )?;
        if bytes.is_empty() {
            Ok(None)
        } else {
            Ok(Some(bytes))
        }
    }

    fn read_object_range(
        sess: &Session,
        object_id: &str,
        range: Range<u64>,
        shutdown: &AtomicBool,
    ) -> Result<Bytes, TransportError> {
        if range.end <= range.start {
            return Ok(Bytes::new());
        }
        let (stream, optimal) = open_default_stream(sess, object_id)?;
        let wanted = (range.end - range.start) as usize;
        let chunk_sz = optimal.clamp(16 * 1024, 256 * 1024) as usize;
        unsafe {
            if range.start > 0 {
                let seek_res = stream.Seek(range.start as i64, STREAM_SEEK_SET, None);
                if seek_res.is_err() {
                    let mut left = range.start;
                    let mut discard = vec![0u8; chunk_sz];
                    while left > 0 && !shutdown.load(Ordering::Relaxed) {
                        let req = (left as usize).min(discard.len()) as u32;
                        let mut read = 0u32;
                        let _ = stream.Read(discard.as_mut_ptr() as *mut _, req, Some(&mut read));
                        if read == 0 {
                            return Ok(Bytes::new());
                        }
                        left -= u64::from(read);
                    }
                }
            }
            let mut out = Vec::with_capacity(wanted.min(256 * 1024));
            let mut buf = vec![0u8; chunk_sz.min(wanted)];
            while out.len() < wanted && !shutdown.load(Ordering::Relaxed) {
                let req = (wanted - out.len()).min(buf.len()) as u32;
                let mut read = 0u32;
                let hr = stream.Read(buf.as_mut_ptr() as *mut _, req, Some(&mut read));
                if read == 0 || hr.is_err() {
                    break;
                }
                out.extend_from_slice(&buf[..read as usize]);
            }
            Ok(Bytes::from(out))
        }
    }

    fn open_default_stream(
        sess: &Session,
        object_id: &str,
    ) -> Result<(IStream, u32), TransportError> {
        let wide_id = to_wide(object_id);
        let mut optimal: u32 = 0;
        let mut out_stream: Option<IStream> = None;
        unsafe {
            sess.resources.GetStream(
                PCWSTR(wide_id.as_ptr()),
                &WPD_RESOURCE_DEFAULT,
                STGM_READ.0,
                &mut optimal,
                &mut out_stream,
            )
        }
        .map_err(map_hresult_to_transport)?;
        let stream = out_stream
            .ok_or_else(|| TransportError::Backend("WPD returned empty stream".to_string()))?;
        Ok((stream, optimal))
    }

    fn pump_stream(
        stream: IStream,
        optimal: u32,
        writer: &mut DuplexStream,
        rt: &tokio::runtime::Runtime,
        shutdown: &AtomicBool,
    ) {
        let chunk_sz = optimal.clamp(64 * 1024, 512 * 1024) as usize;
        let mut buf = vec![0u8; chunk_sz];
        loop {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            let mut read = 0u32;
            let hr = unsafe {
                stream.Read(
                    buf.as_mut_ptr() as *mut _,
                    buf.len() as u32,
                    Some(&mut read),
                )
            };
            if read == 0 {
                break;
            }
            if rt
                .block_on(writer.write_all(&buf[..read as usize]))
                .is_err()
            {
                break;
            }
            if hr.is_err() {
                break;
            }
        }
        let _ = rt.block_on(writer.shutdown());
    }

    fn read_istream_all(
        stream: &IStream,
        chunk_sz: usize,
        shutdown: &AtomicBool,
    ) -> Result<Vec<u8>, TransportError> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; chunk_sz];
        loop {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            let mut read = 0u32;
            let hr = unsafe {
                stream.Read(
                    buf.as_mut_ptr() as *mut _,
                    buf.len() as u32,
                    Some(&mut read),
                )
            };
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > 8 * 1024 * 1024 {
                warn!("Thumbnail resource exceeded 8 MB cap; truncating read");
                break;
            }
            if hr.is_err() {
                break;
            }
        }
        Ok(out)
    }

    fn get_string_prop(vals: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<String> {
        unsafe {
            let raw = vals.GetStringValue(key).ok()?;
            let s = pwstr_to_string(raw);
            CoTaskMemFree(Some(raw.0 as *const _));
            if s.is_empty() {
                None
            } else {
                Some(s)
            }
        }
    }

    fn get_date_prop(vals: &IPortableDeviceValues, key: &PROPERTYKEY) -> Option<i64> {
        // WPD stores dates as OLE `VT_DATE` inside PROPVARIANT (days since 1899-12-30 UTC/local).
        let pv = unsafe { vals.GetValue(key).ok()? };
        let val = pv.to_string();
        parse_iso_or_windows_date(&val)
    }

    fn parse_iso_or_windows_date(raw: &str) -> Option<i64> {
        use chrono::{Local, TimeZone};
        // Minimal parser for common WPD formatted strings (`YYYY/MM/DD:HH:MM:SS.sss` or ISO).
        // Windows WPD formats `VT_DATE` strings in local wall-clock time, so interpret via `Local`.
        let digits: String = raw
            .chars()
            .map(|c| if c.is_ascii_digit() { c } else { ' ' })
            .collect();
        let nums: Vec<i64> = digits
            .split_whitespace()
            .filter_map(|p| p.parse::<i64>().ok())
            .collect();
        if nums.len() < 3 || nums[0] < 1970 || nums[0] > 2100 {
            return None;
        }
        let year = nums[0] as i32;
        let month = nums[1].clamp(1, 12) as u32;
        let day = nums[2].clamp(1, 31) as u32;
        let hour = nums.get(3).copied().unwrap_or(0).clamp(0, 23) as u32;
        let min = nums.get(4).copied().unwrap_or(0).clamp(0, 59) as u32;
        let sec = nums.get(5).copied().unwrap_or(0).clamp(0, 59) as u32;
        Local
            .with_ymd_and_hms(year, month, day, hour, min, sec)
            .earliest()
            .map(|dt| dt.timestamp())
            .or_else(|| {
                Some(
                    days_from_civil(i64::from(year), i64::from(month), i64::from(day)) * 86_400
                        + i64::from(hour) * 3600
                        + i64::from(min) * 60
                        + i64::from(sec),
                )
            })
    }

    /// Howard Hinnant's civil-from-date conversion returning days since Unix epoch.
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn map_hresult_to_transport(err: windows::core::Error) -> TransportError {
        let code = err.code().0 as u32;
        match code {
            0x8007_0005 => TransportError::PermissionDenied(
                "Unlock your phone and tap Allow / File transfer.".to_string(),
            ),
            0x8007_001F | 0x8007_048F | 0x8007_0015 | 0x802A_0006 => TransportError::Disconnected,
            0x8007_0002 | 0x8007_0490 => TransportError::NotFound(err.message()),
            _ => TransportError::Backend(format!("WPD error 0x{code:08x}: {}", err.message())),
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe fn pwstr_to_string(ptr: PWSTR) -> String {
        if ptr.is_null() {
            return String::new();
        }
        unsafe {
            let mut len = 0usize;
            while *ptr.0.add(len) != 0 {
                len += 1;
            }
            String::from_utf16_lossy(std::slice::from_raw_parts(ptr.0, len))
        }
    }
}
