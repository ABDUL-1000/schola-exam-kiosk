//! Windows lockdown for the exam screen.
//!
//! - A low-level keyboard hook swallows the keys that leave a full-screen app: the Windows key,
//!   Alt+Tab, Alt+Esc, Ctrl+Esc, Alt+F4, Ctrl+Shift+Esc (Task Manager), Alt+Space and the
//!   menu key. Ctrl+Alt+Del can't be blocked by any app (Windows reserves it); the exam page
//!   records it as "left the exam page" when focus goes.
//! - Ctrl+Shift+F12 is the invigilator's key: it opens the exit box.
//! - The window is excluded from screenshots and screen recording.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// Keys are blocked while this is true (switched off once an invigilator unlocks the exit).
pub static LOCKED: AtomicBool = AtomicBool::new(true);

static ON_EXIT_KEY: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

#[cfg(windows)]
mod imp {
    use super::{LOCKED, ON_EXIT_KEY};
    use std::sync::atomic::Ordering;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VIRTUAL_KEY, VK_APPS, VK_CONTROL, VK_ESCAPE, VK_F12, VK_F4, VK_LWIN, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, SetWindowDisplayAffinity, SetWindowsHookExW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, MSG, WDA_EXCLUDEFROMCAPTURE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    fn down(k: VIRTUAL_KEY) -> bool {
        // High bit set: the key is down now.
        unsafe { (GetAsyncKeyState(k.0 as i32) as u16 & 0x8000) != 0 }
    }

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            let k = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let vk = VIRTUAL_KEY(k.vkCode as u16);
            let alt = (k.flags.0 & LLKHF_ALTDOWN.0) != 0;
            let ctrl = down(VK_CONTROL);
            let shift = down(VK_SHIFT);
            let is_down = wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN;

            // The invigilator's key works even when unlocked.
            if ctrl && shift && vk == VK_F12 {
                if is_down {
                    if let Some(f) = ON_EXIT_KEY.get() {
                        f();
                    }
                }
                return LRESULT(1);
            }

            if LOCKED.load(Ordering::Relaxed) {
                let blocked = vk == VK_LWIN
                    || vk == VK_RWIN
                    || vk == VK_APPS
                    || (alt && (vk == VK_TAB || vk == VK_ESCAPE || vk == VK_F4 || vk == VK_SPACE))
                    || (ctrl && vk == VK_ESCAPE);
                if blocked {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }

    pub fn start_keyboard_hook() {
        std::thread::spawn(|| unsafe {
            let module = GetModuleHandleW(None).ok();
            let instance = module.map(|m| HINSTANCE(m.0));
            if SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), instance, 0).is_err() {
                eprintln!("[kiosk] keyboard hook failed");
                return;
            }
            // The hook needs a message loop on its thread.
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        });
    }

    pub fn hide_from_capture(hwnd: isize) {
        unsafe {
            let _ = SetWindowDisplayAffinity(HWND(hwnd as *mut core::ffi::c_void), WDA_EXCLUDEFROMCAPTURE);
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn start_keyboard_hook() {}
    pub fn hide_from_capture(_hwnd: isize) {}
}

/// Start blocking keys; `on_exit_key` runs when the invigilator presses Ctrl+Shift+F12.
pub fn start(on_exit_key: impl Fn() + Send + Sync + 'static) {
    let _ = ON_EXIT_KEY.set(Box::new(on_exit_key));
    imp::start_keyboard_hook();
}

pub fn hide_from_capture(hwnd: isize) {
    imp::hide_from_capture(hwnd);
}

pub fn set_locked(locked: bool) {
    LOCKED.store(locked, Ordering::Relaxed);
}
