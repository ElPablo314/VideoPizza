//! The physical displays connected to this computer's graphics cards (NVIDIA, AMD, Intel…).

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayInfo {
    /// Windows device name, e.g. `\\.\DISPLAY2`.
    pub device: String,
    /// The graphics card driving it, e.g. "NVIDIA GeForce RTX 4080".
    pub adapter: String,
    /// The monitor or projector name Windows reports.
    pub monitor: String,
    /// Left, top, right, bottom in desktop pixels.
    pub rect: [i32; 4],
    pub primary: bool,
    /// Refresh rate in Hz (60 when Windows doesn't say).
    pub hz: u32,
}

impl DisplayInfo {
    pub fn width(&self) -> i32 {
        self.rect[2] - self.rect[0]
    }
    pub fn height(&self) -> i32 {
        self.rect[3] - self.rect[1]
    }
    pub fn short_name(&self) -> String {
        self.device.trim_start_matches("\\\\.\\").to_string()
    }
    pub fn is_nvidia(&self) -> bool {
        self.adapter.to_lowercase().contains("nvidia")
    }
}

#[cfg(windows)]
mod win {
    use super::DisplayInfo;
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct MonitorInfoExW {
        cb_size: u32,
        rc_monitor: Rect,
        rc_work: Rect,
        dw_flags: u32,
        sz_device: [u16; 32],
    }

    #[repr(C)]
    struct DisplayDeviceW {
        cb: u32,
        device_name: [u16; 32],
        device_string: [u16; 128],
        state_flags: u32,
        device_id: [u16; 128],
        device_key: [u16; 128],
    }

    impl DisplayDeviceW {
        fn new() -> Self {
            DisplayDeviceW {
                cb: std::mem::size_of::<DisplayDeviceW>() as u32,
                device_name: [0; 32],
                device_string: [0; 128],
                state_flags: 0,
                device_id: [0; 128],
                device_key: [0; 128],
            }
        }
    }

    type EnumProc = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut Rect, isize) -> i32;

    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(hdc: *mut c_void, clip: *const Rect, cb: EnumProc, data: isize) -> i32;
        fn GetMonitorInfoW(hmon: *mut c_void, info: *mut MonitorInfoExW) -> i32;
        fn EnumDisplayDevicesW(device: *const u16, idev: u32, dd: *mut DisplayDeviceW, flags: u32) -> i32;
        fn EnumDisplaySettingsW(device: *const u16, mode: u32, devmode: *mut u8) -> i32;
    }

    /// The display's current refresh rate, from its DEVMODEW (220 bytes; frequency at 184).
    fn refresh(device: &str) -> u32 {
        let mut w: Vec<u16> = device.encode_utf16().collect();
        w.push(0);
        let mut dm = [0u8; 220];
        dm[68..70].copy_from_slice(&220u16.to_le_bytes());
        let ok = unsafe { EnumDisplaySettingsW(w.as_ptr(), 0xFFFF_FFFF, dm.as_mut_ptr()) } != 0;
        let hz = u32::from_le_bytes([dm[184], dm[185], dm[186], dm[187]]);
        if ok && (20..=500).contains(&hz) {
            hz
        } else {
            60
        }
    }

    fn wstr(s: &[u16]) -> String {
        let n = s.iter().position(|c| *c == 0).unwrap_or(s.len());
        String::from_utf16_lossy(&s[..n])
    }

    unsafe extern "system" fn on_monitor(hmon: *mut c_void, _hdc: *mut c_void, _rc: *mut Rect, data: isize) -> i32 {
        let list = &mut *(data as *mut Vec<(String, Rect, bool)>);
        let mut info = MonitorInfoExW {
            cb_size: std::mem::size_of::<MonitorInfoExW>() as u32,
            rc_monitor: Rect::default(),
            rc_work: Rect::default(),
            dw_flags: 0,
            sz_device: [0; 32],
        };
        if GetMonitorInfoW(hmon, &mut info) != 0 {
            list.push((wstr(&info.sz_device), info.rc_monitor, info.dw_flags & 1 != 0));
        }
        1
    }

    pub fn list() -> Vec<DisplayInfo> {
        let mut mons: Vec<(String, Rect, bool)> = vec![];
        unsafe {
            EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), on_monitor, &mut mons as *mut _ as isize);
        }
        // graphics card and monitor names for each display device
        let mut names: Vec<(String, String, String)> = vec![];
        let mut i = 0;
        loop {
            let mut dd = DisplayDeviceW::new();
            if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) } == 0 {
                break;
            }
            let dev = wstr(&dd.device_name);
            let adapter = wstr(&dd.device_string);
            let mut mon = DisplayDeviceW::new();
            let mut wdev: Vec<u16> = dev.encode_utf16().collect();
            wdev.push(0);
            let monitor = if unsafe { EnumDisplayDevicesW(wdev.as_ptr(), 0, &mut mon, 0) } != 0 { wstr(&mon.device_string) } else { String::new() };
            names.push((dev, adapter, monitor));
            i += 1;
        }
        mons.into_iter()
            .map(|(device, r, primary)| {
                let (adapter, monitor) = names
                    .iter()
                    .find(|n| n.0 == device)
                    .map(|n| (n.1.clone(), n.2.clone()))
                    .unwrap_or_default();
                let hz = refresh(&device);
                DisplayInfo { device, adapter, monitor, rect: [r.left, r.top, r.right, r.bottom], primary, hz }
            })
            .collect()
    }
}

/// How long until just after the desktop's next refresh, the exact refresh period in seconds,
/// and that refresh's number (always after `last`, so two frames never share one refresh).
/// None when Windows doesn't give the desktop's timing.
#[cfg(windows)]
pub fn until_next_refresh(last: Option<i64>) -> Option<(std::time::Duration, f64, i64)> {
    use std::ffi::c_void;
    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetCompositionTimingInfo(hwnd: *mut c_void, info: *mut u8) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(c: *mut i64) -> i32;
        fn QueryPerformanceFrequency(f: *mut i64) -> i32;
    }
    // DWM_TIMING_INFO (packed, 292 bytes): qpcRefreshPeriod at 12, qpcVBlank at 28
    let mut b = [0u8; 292];
    b[0..4].copy_from_slice(&292u32.to_le_bytes());
    let (mut now, mut freq) = (0i64, 0i64);
    unsafe {
        if DwmGetCompositionTimingInfo(std::ptr::null_mut(), b.as_mut_ptr()) != 0 {
            return None;
        }
        QueryPerformanceCounter(&mut now);
        QueryPerformanceFrequency(&mut freq);
    }
    let rd = |i: usize| i64::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3], b[i + 4], b[i + 5], b[i + 6], b[i + 7]]);
    let period = rd(12);
    let vblank = rd(28);
    if period <= 0 || freq <= 0 || period > freq / 20 {
        return None;
    }
    // start a little after the refresh, so the frame is ready well before the next one
    let offset = period / 16;
    let mut slot = (now - vblank - offset).div_euclid(period) + 1;
    let mut index = (vblank + offset + slot * period).div_euclid(period);
    if let Some(l) = last {
        if index <= l && l - index < 4 {
            slot += l - index + 1;
            index = l + 1;
        }
    }
    let at = vblank + offset + slot * period;
    let wait = ((at - now).max(0) as f64 / freq as f64).min(0.1);
    Some((std::time::Duration::from_secs_f64(wait), period as f64 / freq as f64, index))
}

/// Every display that is switched on and part of the desktop.
pub fn list() -> Vec<DisplayInfo> {
    #[cfg(windows)]
    {
        win::list()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}
