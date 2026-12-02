mod http;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::null;
use std::sync::{LazyLock, Mutex};
use std::thread;
use uuid::Uuid;
use windows_sys::Win32::Foundation::{CloseHandle, HWND, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CreateEventW, WaitForSingleObject};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

use crate::floating::EXIT_TOOLBOX;
use crate::ui::{Ui, wide};

pub const CHECK: u32 = WM_APP + 80;
pub const READY: u32 = WM_APP + 81;
const DOWNLOADS: &str = "https://downloads.msfpswlai.cn/qingxia";
const MAX_PACKAGE: usize = 32 * 1024 * 1024;

struct Release {
    version: String,
    notes: String,
    sha256: String,
    size: usize,
}

fn version_numbers(version: &str) -> Option<[u32; 3]> {
    let mut components = version.split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let digits = components.next()?;
        if !digits.bytes().all(|b| b.is_ascii_digit())
            || (digits.starts_with('0') && digits.len() > 1)
        {
            return None;
        }
        *part = digits.parse().ok()?;
    }
    components.next().is_none().then_some(result)
}

fn parse_manifest(data: &[u8], local: &str) -> Result<Option<Release>, String> {
    let fields: serde_json::Value =
        serde_json::from_slice(data).map_err(|_| "无法解析发布清单。")?;
    let version = fields["version"].as_str().ok_or("发布清单缺少版本号。")?;
    let release_version = version_numbers(version).ok_or("发布版本格式无效。")?;
    if release_version <= version_numbers(local).ok_or("当前版本格式无效。")? {
        return Ok(None);
    }
    let size = fields["size"]
        .as_u64()
        .filter(|n| (1..=MAX_PACKAGE as u64).contains(n))
        .ok_or("发布包大小无效。")? as usize;
    let hash = fields["sha256"]
        .as_str()
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("发布包校验值无效。")?;
    let notes: String = fields["notes"]
        .as_str()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(600)
        .collect();
    Ok(Some(Release {
        version: version.to_owned(),
        notes,
        size,
        sha256: hash.to_ascii_lowercase(),
    }))
}

enum Outcome {
    Checked(Result<Option<Release>, String>),
    Installed(Result<(), String>),
}

#[derive(Default)]
struct State {
    busy: bool,
    manual: bool,
    ready: Option<Outcome>,
    dismissed: Option<String>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Mutex::default);

fn work(hwnd: HWND, job: impl FnOnce() -> Outcome + Send + 'static) {
    let window = hwnd as usize;
    if let Err(error) = thread::Builder::new()
        .name("qingxia-updates".into())
        .spawn(move || {
            let result = job();
            STATE.lock().unwrap().ready = Some(result);
            unsafe { PostMessageW(window as HWND, READY, 0, 0) };
        })
    {
        STATE.lock().unwrap().busy = false;
        Ui::new(hwnd).status_error(&format!("无法启动更新任务。{error}"));
    }
}

pub fn check(hwnd: HWND, manual: bool) {
    let mut state = STATE.lock().unwrap();
    if state.busy {
        state.manual |= manual;
        drop(state);
        if manual {
            Ui::new(hwnd).status("更新任务正在进行中。");
            unsafe { PostMessageW(hwnd, READY, 0, 0) };
        }
        return;
    }
    state.busy = true;
    state.manual = manual;
    drop(state);
    if manual {
        Ui::new(hwnd).status("正在检查轻匣最新版本…");
    }
    work(hwnd, || {
        Outcome::Checked(
            http::get(format!("{DOWNLOADS}/latest.json"), 16 * 1024)
                .and_then(|bytes| parse_manifest(&bytes, env!("CARGO_PKG_VERSION"))),
        )
    });
}

pub fn finish(hwnd: HWND) {
    let mut state = STATE.lock().unwrap();
    let manual = state.manual;
    if !manual
        && matches!(state.ready, Some(Outcome::Checked(Ok(Some(_)))))
        && unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 }
    {
        return;
    }
    let Some(outcome) = state.ready.take() else {
        return;
    };
    let dismissed = state.dismissed.clone();
    drop(state);
    let ui = Ui::new(hwnd);
    match outcome {
        Outcome::Checked(Ok(Some(release)))
            if manual || dismissed.as_ref() != Some(&release.version) =>
        {
            let note = if release.notes.is_empty() {
                String::new()
            } else {
                format!("\n\n{}", release.notes)
            };
            let message = wide(&format!(
                "发现轻匣 {}（当前 {}）。{note}\n\n下载并重启以安装更新？请先复制或保存正在编辑的内容。",
                release.version,
                env!("CARGO_PKG_VERSION")
            ));
            let accept = unsafe {
                MessageBoxW(
                    hwnd,
                    message.as_ptr(),
                    w!("轻匣更新"),
                    MB_YESNO | MB_ICONINFORMATION | MB_DEFBUTTON2,
                ) == IDYES
            };
            if accept {
                ui.status("正在下载并校验更新，完成后会重启轻匣…");
                work(hwnd, move || Outcome::Installed(prepare(&release)));
                return;
            }
            STATE.lock().unwrap().dismissed = Some(release.version);
            ui.status("已暂缓更新，可在设置中再次检查。");
        }
        Outcome::Checked(Ok(None)) if manual => ui.status("当前已是最新版本。"),
        Outcome::Checked(Err(e)) if manual => ui.status_error(&e),
        Outcome::Installed(Err(e)) => ui.status_error(&e),
        Outcome::Installed(Ok(())) => {
            unsafe { PostMessageW(hwnd, EXIT_TOOLBOX, 0, 0) };
            return;
        }
        _ => {}
    }
    STATE.lock().unwrap().busy = false;
}

fn sha256(bytes: &[u8]) -> Result<String, String> {
    let len = u32::try_from(bytes.len()).map_err(|_| "文件过大。")?;
    let mut digest = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            len,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if status < 0 {
        return Err(format!("Windows 无法校验文件（{status:#x}）。"));
    }
    use std::fmt::Write;
    let mut text = String::with_capacity(64);
    for b in digest {
        write!(text, "{b:02x}").unwrap();
    }
    Ok(text)
}

fn verify_package(release: &Release, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() != release.size || sha256(bytes)? != release.sha256 {
        return Err("更新包校验失败，当前版本已保留。".into());
    }
    let header = bytes
        .get(60..64)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
    if !bytes.starts_with(b"MZ")
        || header.and_then(|pos| bytes.get(pos..)?.get(..6)) != Some(b"PE\0\0\x64\x86")
    {
        return Err("更新包不是 Windows x64 程序。".into());
    }
    Ok(())
}

fn system_powershell() -> Result<PathBuf, String> {
    let mut directory = [0u16; 32768];
    let count =
        unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    if count == 0 || count >= directory.len() {
        return Err("无法找到 Windows 系统目录。".into());
    }
    Ok(PathBuf::from(OsString::from_wide(&directory[..count]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

fn prepare(release: &Release) -> Result<(), String> {
    let target = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = http::get(
        format!("{DOWNLOADS}/v{}/QingXia.exe", release.version),
        release.size,
    )?;
    verify_package(release, &bytes)?;
    let previous = sha256(&fs::read(&target).map_err(|e| e.to_string())?)?;
    let nonce = Uuid::new_v4();
    let staged = target.with_file_name(format!(".qingxia-{nonce}.download"));
    let mut file = File::create_new(&staged)
        .map_err(|e| format!("无法写入程序目录。请将轻匣移到个人目录再升级。{e}"))?;
    let result = (|| {
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        written.map_err(|e| format!("无法保存下载的更新。{e}"))?;
        start_installer(
            &target,
            &staged,
            &previous,
            &release.sha256,
            std::process::id(),
            include_str!("updates/install.ps1"),
        )?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

fn start_installer(
    target: &Path,
    staged: &Path,
    previous: &str,
    digest: &str,
    previous_pid: u32,
    script: &str,
) -> Result<Child, String> {
    let system_shell = system_powershell()?;
    let nonce = Uuid::new_v4();
    let event = format!(r"Local\QingXia.Update.{nonce}");
    let ready = unsafe { CreateEventW(null(), 1, 0, wide(&event).as_ptr()) };
    if ready.is_null() {
        return Err("无法创建更新启动信号。".into());
    }
    let helper = Command::new(system_shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .env("QX_UPDATE_TARGET", target)
        .env("QX_UPDATE_STAGED", staged)
        .env("QX_UPDATE_PID", previous_pid.to_string())
        .env("QX_UPDATE_EVENT", event)
        .env("QX_UPDATE_SHA", digest)
        .env("QX_UPDATE_PREVIOUS", previous)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    let accepted = helper.is_ok() && unsafe { WaitForSingleObject(ready, 15000) == WAIT_OBJECT_0 };
    unsafe { CloseHandle(ready) };
    if !accepted {
        if let Ok(mut child) = helper {
            let _ = child.kill();
            let _ = child.wait();
        }
        return Err("Windows 未能启动安装程序。当前版本已保留。".into());
    }
    helper.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str, hash: &str, size: u64) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"version":version,"sha256":hash,"size":size}))
            .unwrap()
    }

    #[test]
    fn installer_replaces_and_recovers_a_portable_exe() {
        let shell = system_powershell().unwrap();
        let system = shell.ancestors().nth(3).unwrap();
        let original = fs::read(system.join("whoami.exe")).unwrap();
        let valid = fs::read(system.join("hostname.exe")).unwrap();
        let fixture = std::env::temp_dir().join(format!("轻匣 $ & ' {}", Uuid::new_v4()));
        fs::create_dir(&fixture).unwrap();
        let target = fixture.join("My Toolbox.exe");
        let staged = fixture.join(".qingxia-test.download");
        // Keep the unattended failure test from displaying a modal error.
        let script = include_str!("updates/install.ps1").replace(
            "Show-UpdateError $reason",
            "[Console]::Error.WriteLine($reason)",
        );
        for (candidate, success) in [
            (valid.as_slice(), true),
            (b"invalid executable".as_slice(), false),
        ] {
            fs::write(&target, &original).unwrap();
            fs::write(&staged, candidate).unwrap();
            let mut old = Command::new(&shell)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "[Threading.Thread]::Sleep(30000)",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap();
            let mut helper = start_installer(
                &target,
                &staged,
                &sha256(&original).unwrap(),
                &sha256(candidate).unwrap(),
                old.id(),
                &script,
            )
            .unwrap();
            assert_eq!(fs::read(&target).unwrap(), original);
            old.kill().unwrap();
            old.wait().unwrap();
            assert_eq!(helper.wait().unwrap().success(), success);
            let installed = fs::read(&target).unwrap();
            assert!(installed == if success { candidate } else { &original });
            assert!(!staged.exists());
            assert!(fs::read_dir(&fixture).unwrap().count() == 1);
        }
        fs::remove_file(target).unwrap();
        fs::remove_dir(fixture).unwrap();
    }

    #[test]
    fn versions_are_ordered_numerically_and_reject_path_or_prerelease() {
        assert!(version_numbers("1.10.0") > version_numbers("1.9.999"));
        for v in [
            "../1.2.3",
            "1.2.3-beta",
            "1.+2.3",
            "1.2",
            "1.2.3.4",
            "1.02.3",
            "4294967296.1.0",
        ] {
            assert!(version_numbers(v).is_none(), "{v}");
        }
        for v in ["0.1.2", "1.4.0"] {
            assert!(
                parse_manifest(&manifest(v, "", 0), "1.4.0")
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn manifest_and_binary_must_match_size_digest_and_architecture() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut bytes = vec![0; 80];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 64;
        bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
        let hash = sha256(&bytes).unwrap();
        assert!(
            parse_manifest(&manifest("1.5.0", &hash, MAX_PACKAGE as u64 + 1), "1.4.0").is_err()
        );
        assert!(parse_manifest(&manifest("1.5.0", "deadbeef", 80), "1.4.0").is_err());
        let mut r = parse_manifest(&manifest("1.5.0", &hash, 80), "1.4.0")
            .unwrap()
            .unwrap();
        assert!(verify_package(&r, &bytes).is_ok());
        assert!(verify_package(&r, &bytes[..79]).is_err());
        bytes[68] = 0;
        assert!(verify_package(&r, &bytes).is_err());
        r.sha256 = sha256(&bytes).unwrap();
        assert!(verify_package(&r, &bytes).is_err());
    }

    #[test]
    fn platform_manifest_keeps_compatible_update_fields() {
        let hash = "a".repeat(64);
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 1,
            "product": "qingxia",
            "version": "1.5.2",
            "notes": "使用统一下载中心",
            "size": 80,
            "sha256": hash,
            "assets": [{
                "platform": "windows", "arch": "x64", "file": "QingXia.exe",
                "size": 80, "sha256": hash,
                "url": "https://downloads.msfpswlai.cn/qingxia/v1.5.2/QingXia.exe"
            }]
        }))
        .unwrap();
        let release = parse_manifest(&bytes, "1.5.1").unwrap().unwrap();
        assert_eq!(release.version, "1.5.2");
        assert_eq!(release.size, 80);
        assert_eq!(release.sha256, hash);
        assert_eq!(release.notes, "使用统一下载中心");
        assert_eq!(
            format!("{DOWNLOADS}/v{}/QingXia.exe", release.version),
            "https://downloads.msfpswlai.cn/qingxia/v1.5.2/QingXia.exe"
        );
    }
}
