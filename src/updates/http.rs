use std::ffi::c_void;
use std::io;
use std::mem::size_of_val;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::w;

use crate::ui::wide;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(network_error())
        } else {
            Ok(Self(raw))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn network_error() -> String {
    format!("无法连接轻匣更新服务。{}", io::Error::last_os_error())
}

fn checked(result: i32) -> Result<(), String> {
    if result == 0 {
        Err(network_error())
    } else {
        Ok(())
    }
}

fn destination(url: &str) -> Result<(&str, &str), String> {
    let (host, path) = url
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or("更新地址无效。")?;
    if host != "downloads.msfpswlai.cn"
        || path.is_empty()
        || path.contains(['\\', '#'])
        || path.bytes().any(|b| !b.is_ascii_graphic())
    {
        return Err("更新地址不属于受信任的轻匣下载服务。".into());
    }
    Ok((host, path))
}

fn redirect(request: &Handle) -> Result<String, String> {
    // Signed release-asset URLs may exceed the traditional 2,048-character URL limit.
    let mut location = [0u16; 8192];
    let mut bytes = size_of_val(&location) as u32;
    unsafe {
        checked(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_LOCATION,
            null(),
            location.as_mut_ptr().cast(),
            &mut bytes,
            null_mut(),
        ))?;
    }
    String::from_utf16(&location[..bytes as usize / 2]).map_err(|_| "无法识别下载地址。".into())
}

pub(super) fn get(mut url: String, limit: usize) -> Result<Vec<u8>, String> {
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("QingXia-Updater"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        checked(WinHttpSetTimeouts(session.0, 8000, 8000, 10000, 15000))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut buffer = [0u8; 16384];
        for _ in 0..6 {
            let (host, path) = destination(&url)?;
            let connect = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0))?;
            let path = wide(&format!("/{path}"));
            let request = Handle::new(WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH | WINHTTP_FLAG_ESCAPE_DISABLE,
            ))?;
            let disable = WINHTTP_DISABLE_REDIRECTS;
            checked(WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disable).cast(),
                size_of_val(&disable) as u32,
            ))?;
            checked(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            checked(WinHttpReceiveResponse(request.0, null_mut()))?;
            let mut status = 0u32;
            let mut bytes = size_of_val(&status) as u32;
            checked(WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut bytes,
                null_mut(),
            ))?;
            match status {
                301 | 302 | 303 | 307 | 308 => {
                    let new_url = redirect(&request)?;
                    url = if new_url.starts_with('/') && !new_url.starts_with("//") {
                        format!("https://{host}{new_url}")
                    } else {
                        new_url
                    };
                    continue;
                }
                200 => {}
                _ => return Err(format!("轻匣更新服务返回 HTTP {status}。")),
            }
            let mut result = Vec::new();
            loop {
                if Instant::now() >= deadline {
                    return Err("下载超时，请稍后重试。".into());
                }
                let mut read = 0;
                checked(WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut read,
                ))?;
                if read == 0 {
                    return Ok(result);
                }
                if result.len() + read as usize > limit {
                    return Err("更新文件超过预期大小。".into());
                }
                result.extend_from_slice(&buffer[..read as usize]);
            }
        }
    }
    Err("轻匣下载地址重定向次数过多。".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_release_hosts_are_accepted() {
        assert!(destination("https://downloads.msfpswlai.cn/qingxia/latest.json").is_ok());
        assert!(destination("https://downloads.msfpswlai.cn/qingxia/v1.5.1/QingXia.exe").is_ok());
        for bad in [
            "http://github.com/a",
            "http://downloads.msfpswlai.cn/qingxia/latest.json",
            "https://downloads.msfpswlai.cn.attacker.invalid/a",
            "https://downloads.msfpswlai.cn@elsewhere.invalid/a",
            "https://downloads.msfpswlai.cn:8443/a",
            "https://downloads.msfpswlai.cn/a\r\nfoo",
            "https://downloads.msfpswlai.cn/a#fragment",
            "https://downloads.msfpswlai.cn/a\\b",
            "https://downloads.msfpswlai.cn/",
            "https://github.com/yinzhenCoder/qingxia/releases/latest/download/latest.json",
            "https://release-assets.githubusercontent.com/abc?sig=abc%2F",
            "https://github.com.attacker.invalid/a",
            "https://github.com@elsewhere.invalid/a",
            "https://release-assets.githubusercontent.com/a\r\nfoo",
            "https://github.com:8443/a",
        ] {
            assert!(destination(bad).is_err());
        }
    }
}
