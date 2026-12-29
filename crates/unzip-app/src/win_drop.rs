//! Windows 系统文件拖放：Slint 1.19 的 winit 后端不处理资源管理器拖进来的文件，
//! 这里对窗口过程安装 WM_DROPFILES 钩子（DragAcceptFiles + 子类化），收到路径后通过通道送回主线程。

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, LoadIconW, SendMessageW, SetWindowLongPtrW, GWLP_WNDPROC,
    ICON_BIG, ICON_SMALL, WM_DROPFILES, WM_SETICON, WNDPROC,
};

static CHANNEL: OnceLock<Sender<Vec<String>>> = OnceLock::new();
static NAV_CHANNEL: OnceLock<Sender<String>> = OnceLock::new();
static PREV_PROC: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn hook(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // 鼠标侧键（后退/前进）：WM_XBUTTONUP 或部分鼠标发的 WM_APPCOMMAND
    const WM_XBUTTONUP: u32 = 0x020C;
    const WM_XBUTTONDOWN: u32 = 0x020B;
    const WM_APPCOMMAND: u32 = 0x0319;
    if msg == WM_XBUTTONUP || msg == WM_XBUTTONDOWN {
        let btn = ((wparam >> 16) & 0xFFFF) as u16;
        if btn == 1 || btn == 2 {
            if msg == WM_XBUTTONUP {
                if let Some(tx) = NAV_CHANNEL.get() {
                    let _ = tx.send(if btn == 1 {
                        "back".to_string()
                    } else {
                        "forward".to_string()
                    });
                }
            }
            return 1;
        }
    }
    if msg == WM_APPCOMMAND {
        let cmd = ((lparam as usize >> 16) & 0x3FFF) as u32;
        if cmd == 1 || cmd == 2 {
            if let Some(tx) = NAV_CHANNEL.get() {
                let _ = tx.send(if cmd == 1 {
                    "back".to_string()
                } else {
                    "forward".to_string()
                });
            }
            return 1;
        }
    }
    if msg == WM_DROPFILES {
        let hdrop = wparam as HDROP;
        let mut paths: Vec<String> = Vec::new();
        unsafe {
            let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
            for i in 0..count {
                let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, buf.as_mut_ptr(), (len + 1) as u32);
                paths.push(String::from_utf16_lossy(&buf[..len]));
            }
            DragFinish(hdrop);
        }
        if let Some(tx) = CHANNEL.get() {
            let _ = tx.send(paths);
        }
        return 0;
    }
    let prev = PREV_PROC.load(Ordering::SeqCst);
    if prev != 0 {
        let proc: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(prev) };
        unsafe { CallWindowProcW(proc, hwnd, msg, wparam, lparam) }
    } else {
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

/// 给窗口设置标题栏/任务栏图标（资源 ID 1 来自嵌入的 icon.ico）。
pub fn set_window_icon(hwnd: isize) {
    let hwnd = hwnd as HWND;
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        if hinst.is_null() {
            return;
        }
        let icon = LoadIconW(hinst, std::ptr::without_provenance::<u16>(1));
        if icon.is_null() {
            return;
        }
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, icon as isize);
    }
}

/// 设置鼠标侧键（后退/前进）事件的接收通道。
pub fn set_nav_channel(tx: Sender<String>) {
    let _ = NAV_CHANNEL.set(tx);
}

/// 给窗口安装拖放钩子（hwnd 为整数值）。
pub fn install(hwnd: isize, tx: Sender<Vec<String>>) {
    let _ = CHANNEL.set(tx);
    let hwnd = hwnd as HWND;
    unsafe {
        DragAcceptFiles(hwnd, 1);
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, hook as *const () as usize as isize);
        PREV_PROC.store(prev, Ordering::SeqCst);
    }
}

/// 从 Slint 窗口取 Win32 HWND。
pub fn hwnd_of(window: &slint::Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::winit_030::WinitWindowAccessor;

    window
        .with_winit_window(|w| {
            w.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            })
        })
        .flatten()
}

/// 把保存的窗口位置和大小夹回当前虚拟屏幕范围内，避免换显示器/分辨率后窗口跑到屏幕外。
pub fn clamp_window_rect(x: i32, y: i32, w: u32, h: u32) -> (i32, i32, u32, u32) {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics;
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(76),
            GetSystemMetrics(77),
            GetSystemMetrics(78),
            GetSystemMetrics(79),
        )
    };
    if vw < 640 || vh < 480 {
        return (x, y, w.max(640), h.max(480));
    }
    let max_w = (vw as u32).saturating_sub(40).max(640);
    let max_h = (vh as u32).saturating_sub(80).max(480);
    let w = w.clamp(640, max_w);
    let h = h.clamp(480, max_h);
    let min_x = vx;
    let max_x = vx + vw - w as i32;
    let min_y = vy;
    let max_y = vy + vh - h as i32;
    let x = x.clamp(min_x, max_x.max(min_x));
    let y = y.clamp(min_y, max_y.max(min_y));
    (x, y, w, h)
}

/// M0 自测辅助：构造一个 HDROP 并向窗口发送 WM_DROPFILES，等价于资源管理器拖进一个或多个文件。
pub fn simulate_drop(hwnd: isize, path: &str) {
    simulate_drop_many(hwnd, &[path.to_string()]);
}

pub fn simulate_drop_many(hwnd: isize, paths: &[String]) {
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    #[repr(C)]
    struct DropFiles {
        p_files: u32,
        pt_x: i32,
        pt_y: i32,
        f_nc: i32,
        f_wide: i32,
    }

    let mut wide: Vec<u16> = Vec::new();
    for path in paths {
        wide.extend(path.encode_utf16());
        wide.push(0);
    }
    wide.push(0);
    let header = std::mem::size_of::<DropFiles>();
    let size = header + wide.len() * 2;
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size);
        if hglobal.is_null() {
            return;
        }
        let ptr = GlobalLock(hglobal) as *mut u8;
        if ptr.is_null() {
            return;
        }
        let df = ptr as *mut DropFiles;
        (*df).p_files = header as u32;
        (*df).f_wide = 1;
        std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(header), wide.len() * 2);
        GlobalUnlock(hglobal);
        SendMessageW(hwnd as HWND, WM_DROPFILES, hglobal as usize, 0);
    }
}
