//! Manual, user-triggered GitHub Releases updater (`ghanenxra/Rusty-Photos`).
//!
//! Uses Windows-native WinHTTP (system TLS + proxy) and CNG BCrypt SHA-256 so the release
//! binary adds zero third-party networking or crypto crates. Runs strictly when the user clicks
//! "Check for updates" or "Update to vX.Y.Z" in Settings -> About.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

const RELEASES_API_URL: &str =
    "https://api.github.com/repos/ghanenxra/Rusty-Photos/releases/latest";
const OLD_EXE_NAME: &str = "RustyPhotos.old.exe";

/// Parsed semantic version (`major.minor.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim().trim_start_matches(['v', 'V']);
        let core = s.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

/// Verified metadata for a newer GitHub Release containing the Windows exe and checksum file.
#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub exe_name: String,
    pub exe_url: String,
    pub sums_url: String,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
}

fn user_agent() -> String {
    format!("RustyPhotos/{}", env!("CARGO_PKG_VERSION"))
}

/// Check GitHub Releases API once for a newer release than `current_version`.
pub fn check_latest_release(current_version: &str) -> Result<Option<ReleaseInfo>, String> {
    let current = SemVer::parse(current_version)
        .ok_or_else(|| format!("Invalid running version: {current_version}"))?;
    let body = http_get_bytes(
        RELEASES_API_URL,
        Some("application/vnd.github+json"),
        |_, _| {},
    )?;
    let release: GhRelease = serde_json::from_slice(&body)
        .map_err(|e| format!("Could not parse release metadata: {e}"))?;
    let latest = SemVer::parse(&release.tag_name)
        .ok_or_else(|| format!("Invalid release tag: {}", release.tag_name))?;
    if latest <= current {
        return Ok(None);
    }
    let expected_exe = format!("RustyPhotos-{}-windows-x64.exe", release.tag_name);
    let exe_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(&expected_exe))
        .ok_or_else(|| format!("Release {} is missing {expected_exe}.", release.tag_name))?;
    let sums_asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .ok_or_else(|| format!("Release {} is missing SHA256SUMS.txt.", release.tag_name))?;

    Ok(Some(ReleaseInfo {
        tag: release.tag_name,
        exe_name: exe_asset.name.clone(),
        exe_url: exe_asset.browser_download_url.clone(),
        sums_url: sums_asset.browser_download_url.clone(),
    }))
}

/// Parse `<64-hex>  <filename>` or `<64-hex> *<filename>` from `SHA256SUMS.txt`.
pub fn parse_sha256sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let name = name_raw.trim_start_matches('*');
        if name.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

/// Download `info.sums_url` and `info.exe_url` into a temporary file next to the current exe,
/// verifying the exact SHA-256 before returning the verified temp path.
pub fn download_and_verify(
    info: &ReleaseInfo,
    progress_cb: impl Fn(u64, u64),
) -> Result<PathBuf, String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate running exe: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Cannot determine executable directory.".to_string())?;
    let tmp_path = exe_dir.join(format!("RustyPhotos-{}.download.tmp", info.tag));

    let sums_bytes = http_get_bytes(&info.sums_url, None, |_, _| {})?;
    let sums_text =
        String::from_utf8(sums_bytes).map_err(|e| format!("Failed reading SHA256SUMS.txt: {e}"))?;
    let expected = parse_sha256sums(&sums_text, &info.exe_name).ok_or_else(|| {
        format!(
            "Checksum for {} not found in SHA256SUMS.txt.",
            info.exe_name
        )
    })?;

    let exe_bytes = http_get_bytes(&info.exe_url, None, progress_cb)?;
    let actual = sha256_hex(&exe_bytes)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 checksum mismatch for {}. Download discarded.",
            info.exe_name
        ));
    }

    fs::write(&tmp_path, &exe_bytes).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("Cannot write download file (folder may be read-only): {e}")
    })?;
    Ok(tmp_path)
}

/// Windows-safe atomic self-replacement: rename running exe -> `RustyPhotos.old.exe`,
/// move verified download into place (rolling back on error), and launch the new executable.
pub fn apply_windows_update(new_exe: &Path) -> Result<(), String> {
    let current_exe =
        std::env::current_exe().map_err(|e| format!("Cannot locate running exe: {e}"))?;
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "Cannot determine executable directory.".to_string())?;
    let old_exe = exe_dir.join(OLD_EXE_NAME);
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }

    fs::rename(&current_exe, &old_exe)
        .map_err(|e| format!("Could not move current executable out of the way: {e}"))?;
    if let Err(e) = fs::rename(new_exe, &current_exe) {
        let _ = fs::rename(&old_exe, &current_exe);
        return Err(format!(
            "Could not install update (rolled back cleanly): {e}"
        ));
    }

    std::process::Command::new(&current_exe)
        .spawn()
        .map_err(|e| format!("Updated, but failed to relaunch automatically: {e}"))?;
    Ok(())
}

/// Remove any leftover `RustyPhotos.old.exe` left by a prior in-app update.
pub fn cleanup_old_exe() {
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = current_exe.parent() {
        let old = dir.join(OLD_EXE_NAME);
        if old.exists() {
            let _ = fs::remove_file(old);
        }
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Compute lowercase hex SHA-256 via Windows CNG (`BCrypt`).
pub fn sha256_hex(data: &[u8]) -> Result<String, String> {
    #[cfg(windows)]
    {
        use windows::Win32::Security::Cryptography::{
            BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
            BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE,
            BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS, BCRYPT_SHA256_ALGORITHM,
        };
        unsafe {
            let mut alg = BCRYPT_ALG_HANDLE::default();
            let st = BCryptOpenAlgorithmProvider(
                &mut alg,
                BCRYPT_SHA256_ALGORITHM,
                None,
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            );
            if st.is_err() {
                return Err(format!("BCryptOpenAlgorithmProvider failed: {st:?}"));
            }
            let mut hash = BCRYPT_HASH_HANDLE::default();
            let st2 = BCryptCreateHash(alg, &mut hash, None, None, 0);
            if st2.is_err() {
                let _ = BCryptCloseAlgorithmProvider(alg, 0);
                return Err(format!("BCryptCreateHash failed: {st2:?}"));
            }
            let st3 = if data.is_empty() {
                st2
            } else {
                BCryptHashData(hash, data, 0)
            };
            let mut out = [0u8; 32];
            let st4 = if st3.is_ok() {
                BCryptFinishHash(hash, &mut out, 0)
            } else {
                st3
            };
            let _ = BCryptDestroyHash(hash);
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
            if st4.is_err() {
                return Err(format!("SHA-256 calculation failed: {st4:?}"));
            }
            Ok(hex_lower(&out))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = data;
        Err("In-app updates are only supported on Windows.".to_string())
    }
}

fn http_get_bytes(
    url: &str,
    accept: Option<&str>,
    progress_cb: impl Fn(u64, u64),
) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use windows::core::{PCWSTR, PWSTR};
        use windows::Win32::Networking::WinHttp::{
            WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
            WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
            URL_COMPONENTS, WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE,
            WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
        };

        struct HGuard(*mut c_void);
        impl Drop for HGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        let _ = WinHttpCloseHandle(self.0);
                    }
                }
            }
        }

        let wide_url: Vec<u16> = url.encode_utf16().collect();
        let mut host_buf = vec![0u16; 256];
        let mut path_buf = vec![0u16; 2048];
        let mut extra_buf = vec![0u16; 1024];
        let mut comps = URL_COMPONENTS {
            dwStructSize: std::mem::size_of::<URL_COMPONENTS>() as u32,
            lpszHostName: PWSTR(host_buf.as_mut_ptr()),
            dwHostNameLength: host_buf.len() as u32,
            lpszUrlPath: PWSTR(path_buf.as_mut_ptr()),
            dwUrlPathLength: path_buf.len() as u32,
            lpszExtraInfo: PWSTR(extra_buf.as_mut_ptr()),
            dwExtraInfoLength: extra_buf.len() as u32,
            ..Default::default()
        };

        unsafe {
            WinHttpCrackUrl(&wide_url, 0, &mut comps)
                .map_err(|_| "Invalid download URL.".to_string())?;
            let host = String::from_utf16_lossy(&host_buf[..comps.dwHostNameLength as usize]);
            let mut path = String::from_utf16_lossy(&path_buf[..comps.dwUrlPathLength as usize]);
            if comps.dwExtraInfoLength > 0 {
                path.push_str(&String::from_utf16_lossy(
                    &extra_buf[..comps.dwExtraInfoLength as usize],
                ));
            }
            if path.is_empty() {
                path.push('/');
            }

            let agent_w: Vec<u16> = user_agent().encode_utf16().chain(Some(0)).collect();
            let session = HGuard(WinHttpOpen(
                PCWSTR(agent_w.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ));
            if session.0.is_null() {
                return Err("Could not initialize WinHTTP session.".to_string());
            }

            let host_w: Vec<u16> = host.encode_utf16().chain(Some(0)).collect();
            let conn = HGuard(WinHttpConnect(
                session.0,
                PCWSTR(host_w.as_ptr()),
                comps.nPort,
                0,
            ));
            if conn.0.is_null() {
                return Err("Could not reach GitHub. Check your internet connection.".to_string());
            }

            let verb_w: Vec<u16> = "GET".encode_utf16().chain(Some(0)).collect();
            let path_w: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
            let req = HGuard(WinHttpOpenRequest(
                conn.0,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            ));
            if req.0.is_null() {
                return Err("Could not create HTTPS request.".to_string());
            }

            let headers_w: Option<Vec<u16>> = accept.map(|a| {
                format!("Accept: {a}\r\n")
                    .encode_utf16()
                    .collect::<Vec<u16>>()
            });
            WinHttpSendRequest(req.0, headers_w.as_deref(), None, 0, 0, 0).map_err(|_| {
                "Could not reach GitHub. Check your internet connection.".to_string()
            })?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|_| {
                "Could not reach GitHub. Check your internet connection.".to_string()
            })?;

            let mut status: u32 = 0;
            let mut status_sz = std::mem::size_of::<u32>() as u32;
            let _ = WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut status_sz,
                std::ptr::null_mut(),
            );
            if status == 403 || status == 429 {
                return Err("GitHub rate limit reached. Try again later.".to_string());
            }
            if !(200..300).contains(&status) {
                return Err(format!("GitHub returned HTTP {status}. Try again later."));
            }

            let mut cl_buf = [0u16; 32];
            let mut cl_bytes = (cl_buf.len() * 2) as u32;
            let total: u64 = if WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_CONTENT_LENGTH,
                PCWSTR::null(),
                Some(cl_buf.as_mut_ptr() as *mut _),
                &mut cl_bytes,
                std::ptr::null_mut(),
            )
            .is_ok()
            {
                let chars = (cl_bytes as usize / 2).min(cl_buf.len());
                String::from_utf16_lossy(&cl_buf[..chars])
                    .trim_matches('\0')
                    .trim()
                    .parse()
                    .unwrap_or(0)
            } else {
                0
            };

            let mut out = Vec::new();
            let mut chunk = vec![0u8; 64 * 1024];
            loop {
                let mut read = 0u32;
                WinHttpReadData(
                    req.0,
                    chunk.as_mut_ptr() as *mut _,
                    chunk.len() as u32,
                    &mut read,
                )
                .map_err(|e| format!("Download interrupted: {e}"))?;
                if read == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..read as usize]);
                progress_cb(out.len() as u64, total);
                if out.len() > 64 * 1024 * 1024 {
                    return Err("Downloaded file exceeded 64 MB safety cap.".to_string());
                }
            }
            Ok(out)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (url, accept, progress_cb);
        Err("In-app updates are only supported on Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parses_and_compares_tags() {
        assert!(SemVer::parse("v1.3.0") > SemVer::parse("1.2.1"));
        assert_eq!(SemVer::parse("v1.3.0"), SemVer::parse("1.3.0"));
        assert!(SemVer::parse("v1.10.0") > SemVer::parse("v1.9.9"));
        assert!(SemVer::parse("not-a-version").is_none());
    }

    #[test]
    fn parses_sha256sums_and_hashes_bytes() {
        let expected = sha256_hex(b"rustyphotos").expect("sha256");
        assert_eq!(expected.len(), 64);
        assert_eq!(
            sha256_hex(b"").expect("empty sha256"),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let text = format!(
            "{expected}  RustyPhotos-v1.3.0-windows-x64.exe\n\
             aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa *other.exe\n"
        );
        assert_eq!(
            parse_sha256sums(&text, "RustyPhotos-v1.3.0-windows-x64.exe"),
            Some(expected)
        );
        assert_eq!(parse_sha256sums(&text, "missing.exe"), None);
    }
}
