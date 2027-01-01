//! Small Windows context probes used by smart-page conditions:
//! the foreground application's executable name and AC/battery state.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    /// AC line is connected.
    pub ac: bool,
    /// Running on battery power (AC offline and a battery exists).
    pub on_battery: bool,
}

#[cfg(windows)]
pub fn foreground_process() -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid == 0 {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = std::path::Path::new(&full)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or(full);
        Some(name.to_lowercase())
    }
}

#[cfg(not(windows))]
pub fn foreground_process() -> Option<String> {
    None
}

#[cfg(windows)]
pub fn power() -> Option<PowerState> {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    unsafe {
        let mut s: SYSTEM_POWER_STATUS = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) == 0 {
            return None;
        }
        // 255 = unknown
        match s.ACLineStatus {
            0 => Some(PowerState {
                ac: false,
                on_battery: s.BatteryFlag != 128 && s.BatteryFlag != 255,
            }),
            1 => Some(PowerState {
                ac: true,
                on_battery: false,
            }),
            _ => None,
        }
    }
}

#[cfg(not(windows))]
pub fn power() -> Option<PowerState> {
    None
}
