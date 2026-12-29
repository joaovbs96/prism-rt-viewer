//! The viewer's own window on Windows: finding it, whether it is minimised, and a picture of its contents.

use hydra_viewport_ipc_rune::Rgba8;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
pub struct Hwnd(pub HWND);
// SAFETY: a window handle is a number that any thread may use; a call with a stale one fails.
unsafe impl Send for Hwnd {}
unsafe impl Sync for Hwnd {}

/// The largest visible top-level window of this process.
pub fn own_window() -> Option<Hwnd> {
    struct Find {
        best: HWND,
        area: i64,
    }
    unsafe extern "system" fn look(h: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the `Find` below, which outlives the enumeration and which nothing else uses meanwhile.
        let f = unsafe { &mut *(l as *mut Find) };
        let mut pid = 0u32;
        // SAFETY: the process id goes to a local.
        let visible = unsafe {
            GetWindowThreadProcessId(h, &mut pid);
            IsWindowVisible(h) != 0
        };
        if visible && pid == std::process::id() {
            let (w, height) = client_size(Hwnd(h));
            let area = w as i64 * height as i64;
            if area > f.area {
                *f = Find { best: h, area };
            }
        }
        1
    }
    let mut f = Find { best: std::ptr::null_mut(), area: 0 };
    // SAFETY: `look` takes the pointer as what it is, and the call returns after its last use.
    unsafe { EnumWindows(Some(look), &mut f as *mut Find as LPARAM) };
    (!f.best.is_null()).then_some(Hwnd(f.best))
}

fn client_size(h: Hwnd) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: the rectangle goes to a local.
    unsafe { GetClientRect(h.0, &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

/// The window's own client contents (PrintWindow): never the desktop.
pub fn grab(h: Hwnd) -> Option<Rgba8> {
    let (w, height) = client_size(h);
    if w <= 0 || height <= 0 {
        return None;
    }
    let mut px = vec![0u8; w as usize * height as usize * 4];
    // SAFETY: `px` holds the rows that the header describes, 32 bits a pixel; each object is let go once, after its
    // last use, and none is selected into a context by then.
    let ok = unsafe {
        let src = GetDC(h.0);
        let mem = CreateCompatibleDC(src);
        let bmp = CreateCompatibleBitmap(src, w, height);
        let old = SelectObject(mem, bmp as _);
        let printed = PrintWindow(h.0, mem, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = w;
        // Negative: the top row comes first.
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        SelectObject(mem, old);
        let read = GetDIBits(mem, bmp, 0, height as u32, px.as_mut_ptr() as _, &mut info, DIB_RGB_COLORS) != 0;
        DeleteObject(bmp as _);
        DeleteDC(mem);
        ReleaseDC(h.0, src);
        printed && read
    };
    if !ok {
        return None;
    }
    if px.chunks_exact(4).step_by(97).all(|c| c[0] < 3 && c[1] < 3 && c[2] < 3) {
        eprintln!("[shot] the window reads back black");
    }
    for c in px.chunks_exact_mut(4) {
        c.swap(0, 2);
        c[3] = 255;
    }
    Some(Rgba8 { w: w as u32, h: height as u32, px })
}

pub fn is_minimized(h: Hwnd) -> bool {
    // SAFETY: the call takes no pointers.
    unsafe { IsIconic(h.0) != 0 }
}
