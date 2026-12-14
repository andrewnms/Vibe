//! Windows native window integration.

use gpui::Window;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            DefWindowProcW, HTCAPTION, WM_NCDESTROY, WM_NCLBUTTONDBLCLK, WM_NCLBUTTONDOWN,
        },
    },
};
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// GPUI routes nonclient clicks through client-area handlers. Keep caption
/// dragging and double-click maximize in Windows' default procedure so a
/// client handler cannot swallow them.
pub(crate) fn enable_native_caption(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    unsafe {
        if SetWindowSubclass(handle.hwnd.get() as HWND, Some(caption_proc), 1, 0) == 0 {
            eprintln!("kkode: couldn't install native caption handling");
        }
    }
}

unsafe extern "system" fn caption_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if matches!(msg, WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK) && wparam == HTCAPTION as usize {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(caption_proc), id);
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static SWALLOWED: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn swallow_caption(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_NCLBUTTONDBLCLK {
            SWALLOWED.fetch_add(1, Ordering::SeqCst);
            return 0;
        }
        unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
    }

    #[test]
    fn native_caption_bypasses_client_handlers() {
        // A real HWND with a handler that swallows caption clicks, like a
        // client-area GPUI handler. No interactive login or graphics device is needed.
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        unsafe {
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                200,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            assert_ne!(SetWindowSubclass(hwnd, Some(swallow_caption), 2, 0), 0);
            SendMessageW(hwnd, WM_NCLBUTTONDBLCLK, HTCAPTION as usize, 0);
            assert_eq!(SWALLOWED.load(Ordering::SeqCst), 1);
            assert_eq!(IsZoomed(hwnd), 0);

            assert_ne!(SetWindowSubclass(hwnd, Some(caption_proc), 1, 0), 0);
            SendMessageW(hwnd, WM_NCLBUTTONDBLCLK, HTCAPTION as usize, 0);
            let maximized = IsZoomed(hwnd);
            let swallowed = SWALLOWED.load(Ordering::SeqCst);
            DestroyWindow(hwnd);
            assert_ne!(maximized, 0, "Windows must handle double-click maximize");
            assert_eq!(
                swallowed, 1,
                "the client handler must not receive caption clicks"
            );
        }
    }
}
