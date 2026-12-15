//! Show mode: VideoPizza owns the computer for the show. The window stays full screen and on
//! top; Windows keys that would take it away (Start, Alt+Tab, Alt+Esc, Ctrl+Esc, Alt+F4) are
//! held back; other programs can't bring themselves in front; the computer and screens never
//! sleep; and VideoPizza gets the processor first (high priority, multimedia scheduling, no
//! power saving, 1 ms timers). A window covering the whole screen is what Windows treats as a
//! full-screen app, which turns on "do not disturb" for notifications by itself.
//! Everything is put back when show mode ends (or the app closes).

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};

    #[repr(C)]
    struct KbdLl {
        vk: u32,
        scan: u32,
        flags: u32,
        time: u32,
        extra: usize,
    }

    #[repr(C)]
    struct Throttle {
        version: u32,
        control: u32,
        state: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowsHookExW(id: i32, f: unsafe extern "system" fn(i32, usize, isize) -> isize, hmod: *mut c_void, thread: u32) -> isize;
        fn UnhookWindowsHookEx(h: isize) -> i32;
        fn CallNextHookEx(h: isize, code: i32, w: usize, l: isize) -> isize;
        fn GetAsyncKeyState(key: i32) -> i16;
        fn LockSetForegroundWindow(code: u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn SetPriorityClass(p: *mut c_void, class: u32) -> i32;
        fn SetThreadExecutionState(flags: u32) -> u32;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn SetProcessInformation(p: *mut c_void, class: i32, info: *const c_void, size: u32) -> i32;
    }
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
        fn timeEndPeriod(ms: u32) -> u32;
    }
    #[link(name = "avrt")]
    extern "system" {
        fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> isize;
        fn AvRevertMmThreadCharacteristics(h: isize) -> i32;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHQueryUserNotificationState(state: *mut i32) -> i32;
    }

    static HOOK: AtomicIsize = AtomicIsize::new(0);

    unsafe extern "system" fn keys(code: i32, w: usize, l: isize) -> isize {
        if code == 0 && l != 0 {
            let k = &*(l as *const KbdLl);
            let alt = k.flags & 0x20 != 0;
            let ctrl = (GetAsyncKeyState(0x11) as u16 & 0x8000) != 0;
            let block = matches!(k.vk, 0x5B | 0x5C) // Windows keys
                || (alt && matches!(k.vk, 0x09 | 0x1B | 0x73)) // Alt+Tab, Alt+Esc, Alt+F4
                || (ctrl && k.vk == 0x1B); // Ctrl+Esc
            if block {
                return 1;
            }
        }
        CallNextHookEx(HOOK.load(Ordering::Relaxed), code, w, l)
    }

    pub struct State {
        mmcss: isize,
    }

    pub fn enter() -> State {
        unsafe {
            let p = GetCurrentProcess();
            SetPriorityClass(p, 0x80); // HIGH_PRIORITY_CLASS
            // keep the computer and the screens awake
            SetThreadExecutionState(0x8000_0000 | 0x1 | 0x2);
            timeBeginPeriod(1);
            // never slow VideoPizza down to save power
            let t = Throttle { version: 1, control: 1, state: 0 };
            SetProcessInformation(p, 4, &t as *const _ as *const c_void, std::mem::size_of::<Throttle>() as u32);
            // the drawing thread gets the multimedia scheduling class
            let task: Vec<u16> = "Playback\0".encode_utf16().collect();
            let mut idx = 0u32;
            let mmcss = AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut idx);
            // other programs can't jump in front
            LockSetForegroundWindow(1);
            if HOOK.load(Ordering::Relaxed) == 0 {
                let h = SetWindowsHookExW(13, keys, GetModuleHandleW(std::ptr::null()), 0);
                HOOK.store(h, Ordering::Relaxed);
            }
            State { mmcss }
        }
    }

    pub fn leave(s: State) {
        unsafe {
            let h = HOOK.swap(0, Ordering::Relaxed);
            if h != 0 {
                UnhookWindowsHookEx(h);
            }
            LockSetForegroundWindow(2);
            if s.mmcss != 0 {
                AvRevertMmThreadCharacteristics(s.mmcss);
            }
            let p = GetCurrentProcess();
            let t = Throttle { version: 1, control: 0, state: 0 };
            SetProcessInformation(p, 4, &t as *const _ as *const c_void, std::mem::size_of::<Throttle>() as u32);
            timeEndPeriod(1);
            SetThreadExecutionState(0x8000_0000);
            SetPriorityClass(p, 0x20); // NORMAL_PRIORITY_CLASS
        }
    }

    /// What Windows says about notifications now (for the interface and the self-test).
    pub fn notifications() -> &'static str {
        let mut s = 0i32;
        if unsafe { SHQueryUserNotificationState(&mut s) } != 0 {
            return "sconosciuto";
        }
        match s {
            1 => "possono comparire",
            2 => "bloccate (app a tutto schermo)",
            3 => "bloccate (gioco a tutto schermo)",
            4 => "bloccate (presentazione)",
            5 => "possono comparire",
            6 => "bloccate (non disturbare / app a tutto schermo)",
            7 => "bloccate (app a tutto schermo)",
            _ => "sconosciuto",
        }
    }
}

/// Show mode while it is on (put back when dropped).
pub struct ShowMode {
    #[cfg(windows)]
    state: Option<win::State>,
}

impl ShowMode {
    pub fn enter() -> ShowMode {
        ShowMode {
            #[cfg(windows)]
            state: Some(win::enter()),
        }
    }

    pub fn notifications(&self) -> &'static str {
        #[cfg(windows)]
        {
            win::notifications()
        }
        #[cfg(not(windows))]
        {
            "sconosciuto"
        }
    }
}

impl Drop for ShowMode {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(s) = self.state.take() {
            win::leave(s);
        }
    }
}
