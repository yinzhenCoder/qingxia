use std::env;
use std::mem::{size_of, size_of_val};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
    ERROR_UNSUPPORTED_TYPE,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_BINARY, REG_DWORD, REG_SZ, RRF_NOEXPAND, RRF_RT_REG_BINARY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::core::PCWSTR;
use windows_sys::w;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("OfflineToolbox");
const SETTINGS_KEY: PCWSTR = w!("Software\\OfflineToolbox");
const BALL_VALUE: PCWSTR = w!("FloatingBall");
const DOCK_VALUE: PCWSTR = w!("FloatingBallDock");
const VISIBLE_TOOLS: PCWSTR = w!("VisibleTools");
const TOOL_ORDER: PCWSTR = w!("ToolOrder");
const CHECK_UPDATES: PCWSTR = w!("CheckUpdates");
// Keep IDs stable: their positions are stored in the visibility mask and custom order.
pub const TOOL_NAMES: [&str; 9] = [
    "JSON 美化",
    "时间戳",
    "UUID 生成",
    "身份证号",
    "时间差值",
    "URL 编解码",
    "JWT 编解码",
    "Base64 编解码",
    "时钟与倒计时",
];
pub type ToolOrder = [usize; TOOL_NAMES.len()];
const ALL_TOOLS: u32 = (1 << TOOL_NAMES.len()) - 1;

pub fn visible_tools() -> u32 {
    // Store hidden tools so tools added in future versions appear by default.
    if let Some(hidden) = read_dword(w!("HiddenTools")) {
        return !hidden & ALL_TOOLS;
    }
    let original_tools = 0b1111;
    let previous = read_dword(VISIBLE_TOOLS).unwrap_or(original_tools);
    (previous | !original_tools) & ALL_TOOLS
}

pub fn set_visible_tools(mask: u32) -> Result<(), String> {
    write_dword(w!("HiddenTools"), !mask & ALL_TOOLS)
        .map_err(|status| format!("无法保存工具列表（错误 {status}）。"))
}

pub fn first_visible_tool(mask: u32, order: &ToolOrder) -> usize {
    order
        .iter()
        .copied()
        .find(|&index| mask & (1 << index) != 0)
        .unwrap_or(TOOL_NAMES.len())
}

pub fn tool_order() -> ToolOrder {
    let mut stored = [0u8; u32::BITS as usize];
    let mut length = stored.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SETTINGS_KEY,
            TOOL_ORDER,
            RRF_RT_REG_BINARY,
            null_mut(),
            stored.as_mut_ptr().cast(),
            &mut length,
        )
    };
    normalize_tool_order(if status == ERROR_SUCCESS {
        &stored[..length as usize]
    } else {
        &[]
    })
}

fn normalize_tool_order(stored: &[u8]) -> ToolOrder {
    if stored.is_empty() {
        return [0, 1, 4, 8, 2, 3, 5, 6, 7];
    }
    let mut order = [0; TOOL_NAMES.len()];
    let mut count = 0;
    let mut seen = 0u32;
    for index in stored
        .iter()
        .copied()
        .map(usize::from)
        .chain(0..TOOL_NAMES.len())
    {
        if index < TOOL_NAMES.len() && seen & (1 << index) == 0 {
            seen |= 1 << index;
            order[count] = index;
            count += 1;
        }
    }
    order
}

pub fn set_tool_order(order: ToolOrder) -> Result<(), String> {
    let stored = order.map(|index| index as u8);
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            SETTINGS_KEY,
            TOOL_ORDER,
            REG_BINARY,
            stored.as_ptr().cast(),
            stored.len() as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("无法保存工具顺序（错误 {status}）。"))
    }
}

pub fn check_updates() -> bool {
    read_dword(CHECK_UPDATES) == Some(1)
}

pub fn set_check_updates(enabled: bool) -> Result<(), String> {
    write_dword(CHECK_UPDATES, u32::from(enabled))
        .map_err(|status| format!("无法保存更新设置（错误 {status}）。"))
}
const SCHEME_VALUE: PCWSTR = w!("ColorScheme");
const STARTUP_ARG: &str = "--startup";
// Windows limits HKCU Run command lines to 260 characters.
const RUN_LIMIT: usize = 260;
const COLOR_MASK: u32 = 0x00ff_ffff;
const DEFAULT_SCHEME: (u32, u32) = (0, 0x005e_650c);
const CUSTOM_SCHEME: u32 = 3;

pub fn start_enabled() -> Result<bool, String> {
    let mut registered = [0u16; RUN_LIMIT + 1];
    let mut bytes = size_of_val(&registered) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ | RRF_NOEXPAND,
            null_mut(),
            registered.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_MORE_DATA | ERROR_UNSUPPORTED_TYPE => {
            Ok(false)
        }
        ERROR_SUCCESS => {
            let command = current_command()?;
            Ok(bytes as usize == size_of_val(command.as_slice())
                && registered[..command.len()] == command)
        }
        _ => Err(format!("无法读取开机启动设置（错误 {status}）。")),
    }
}

pub fn set_start_enabled(enabled: bool) -> Result<(), String> {
    let status = if enabled {
        let command = current_command()?;
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                RUN_VALUE,
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command.as_slice()) as u32,
            )
        }
    } else {
        let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, RUN_VALUE) };
        if matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Ok(());
        }
        status
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("无法更新开机启动设置（错误 {status}）。"))
    }
}

pub fn ball_enabled() -> bool {
    read_dword(BALL_VALUE) == Some(1)
}

pub fn set_ball_enabled(enabled: bool) -> Result<(), String> {
    write_dword(BALL_VALUE, u32::from(enabled))
        .map_err(|status| format!("无法保存悬浮球设置（错误 {status}）。"))
}

pub fn docking_enabled() -> bool {
    read_dword(DOCK_VALUE) != Some(0)
}

pub fn set_docking_enabled(enabled: bool) -> Result<(), String> {
    write_dword(DOCK_VALUE, u32::from(enabled))
        .map_err(|status| format!("无法保存自动贴边设置（错误 {status}）。"))
}

pub fn color_scheme() -> (u32, u32) {
    read_dword(SCHEME_VALUE)
        .and_then(unpack_color_scheme)
        .unwrap_or(DEFAULT_SCHEME)
}

pub fn set_color_scheme(choice: u32, custom_rgb: u32) -> Result<(), String> {
    let packed = pack_color_scheme(choice, custom_rgb).ok_or("主题配色无效。")?;
    write_dword(SCHEME_VALUE, packed)
        .map_err(|status| format!("无法保存主题配色（错误 {status}）。"))
}

fn pack_color_scheme(choice: u32, custom_rgb: u32) -> Option<u32> {
    (choice <= CUSTOM_SCHEME && custom_rgb <= COLOR_MASK).then_some((choice << 24) | custom_rgb)
}

fn unpack_color_scheme(packed: u32) -> Option<(u32, u32)> {
    let choice = packed >> 24;
    (choice <= CUSTOM_SCHEME).then_some((choice, packed & COLOR_MASK))
}

fn read_dword(name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            SETTINGS_KEY,
            name,
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut bytes,
        )
    };
    (status == ERROR_SUCCESS && bytes as usize == size_of::<u32>()).then_some(value)
}

fn write_dword(name: PCWSTR, value: u32) -> Result<(), u32> {
    let status = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            SETTINGS_KEY,
            name,
            REG_DWORD,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(status)
    }
}

pub fn launched_at_login() -> bool {
    env::args_os().skip(1).any(|arg| arg == STARTUP_ARG)
}

fn current_command() -> Result<Vec<u16>, String> {
    let executable = env::current_exe().map_err(|_| "无法定位工具箱程序。")?;
    startup_command(&executable)
}

fn startup_command(executable: &Path) -> Result<Vec<u16>, String> {
    if !executable.is_absolute() {
        return Err("无法获取工具箱的绝对路径。".into());
    }
    let quote = u16::from(b'"');
    let mut command = vec![quote];
    for unit in executable.as_os_str().encode_wide() {
        if unit == 0 || unit == quote {
            return Err("工具箱路径含有无效字符。".into());
        }
        command.push(unit);
    }
    command.extend([quote, u16::from(b' ')]);
    command.extend(STARTUP_ARG.encode_utf16());
    if command.len() > RUN_LIMIT {
        return Err("工具箱路径过长，请移到较短的路径后再开启。".into());
    }
    command.push(0);
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_visible_tool_skips_hidden_entries_or_opens_settings() {
        let order = normalize_tool_order(&[7, 3, 2]);
        assert_eq!(first_visible_tool(ALL_TOOLS, &order), 7);
        assert_eq!(first_visible_tool(0b1100, &order), 3);
        assert_eq!(first_visible_tool(1 << 12, &order), TOOL_NAMES.len());
        assert_eq!(first_visible_tool(0, &order), TOOL_NAMES.len());
    }

    #[test]
    fn tool_order_keeps_known_ids_and_appends_missing_tools() {
        assert_eq!(normalize_tool_order(&[]), [0, 1, 4, 8, 2, 3, 5, 6, 7]);
        assert_eq!(
            normalize_tool_order(&[4, 1, 0, 3, 2]),
            [4, 1, 0, 3, 2, 5, 6, 7, 8]
        );
        assert_eq!(
            normalize_tool_order(&[7, 1, 1, 255, 6]),
            [7, 1, 6, 0, 2, 3, 4, 5, 8]
        );
    }

    #[test]
    fn startup_command_quotes_unicode_and_spaces() {
        let path = Path::new(r"D:\我的工具\离线工具箱.exe");
        let encoded = startup_command(path).unwrap();
        assert_eq!(encoded.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&encoded[..encoded.len() - 1]).unwrap(),
            format!("\"{}\" --startup", path.display())
        );
    }

    #[test]
    fn startup_command_rejects_relative_and_too_long_paths() {
        assert!(startup_command(Path::new("OfflineToolbox.exe")).is_err());
        let long = format!(r"C:\{}\OfflineToolbox.exe", "a".repeat(250));
        assert!(startup_command(Path::new(&long)).is_err());
    }

    #[test]
    fn color_scheme_preserves_custom_color_for_each_choice() {
        for choice in 0..=CUSTOM_SCHEME {
            for color in [0, DEFAULT_SCHEME.1, COLOR_MASK] {
                let packed = pack_color_scheme(choice, color).unwrap();
                assert_eq!(unpack_color_scheme(packed), Some((choice, color)));
            }
        }
    }

    #[test]
    fn color_scheme_rejects_invalid_values() {
        assert!(pack_color_scheme(CUSTOM_SCHEME + 1, 0).is_none());
        assert!(pack_color_scheme(0, COLOR_MASK + 1).is_none());
        assert!(unpack_color_scheme(u32::MAX).is_none());
    }
}
