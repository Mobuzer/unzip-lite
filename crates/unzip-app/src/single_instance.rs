//! 单实例保护：双击程序图标时，如果已经有一个主窗口，就把现有窗口带到前台并退出新进程。
//!
//! 只针对“无文件参数”的普通启动；双击压缩包 / 右键解压 / 发送到 等带参数的启动仍走各自原有流程，
//! 避免把用户要打开的文件吞掉。

use std::time::Duration;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{AttachThreadInput, CreateMutexW, GetCurrentThreadId};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic,
    SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
};

/// 互斥体在进程生命周期内保持打开；Drop 时由系统释放。
#[cfg(windows)]
pub struct InstanceGuard(HANDLE);

#[cfg(windows)]
impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
pub struct InstanceGuard;

pub enum Acquire {
    /// 当前进程是唯一实例，guard 需要一直存活到程序退出。
    Primary(InstanceGuard),
    /// 已经有实例在运行，调用方应聚焦现有窗口后直接退出。
    AlreadyRunning,
    /// 互斥体创建失败（极端情况），不阻止程序启动。
    Unavailable,
}

#[cfg(windows)]
pub fn acquire() -> Acquire {
    let name: Vec<u16> = "Local\\UnzipLite.SingleInstance.v1"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        return Acquire::Unavailable;
    }
    let err = unsafe { GetLastError() };
    if err == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(handle);
        }
        Acquire::AlreadyRunning
    } else {
        Acquire::Primary(InstanceGuard(handle))
    }
}

#[cfg(not(windows))]
pub fn acquire() -> Acquire {
    Acquire::Unavailable
}

/// 找到已经在运行的主窗口并恢复/置前；程序刚启动时窗口可能还没建好，短暂重试。
#[cfg(windows)]
pub fn focus_existing() -> bool {
    let title: Vec<u16> = "UnzipLite"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    for _ in 0..30 {
        let hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if !hwnd.is_null() {
            unsafe {
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                } else {
                    ShowWindow(hwnd, SW_SHOW);
                }
                // 把当前线程与前台窗口/目标窗口的输入队列临时挂接，绕过系统的前台锁限制。
                let fg = GetForegroundWindow();
                let cur_tid = GetCurrentThreadId();
                let fg_tid = if fg.is_null() {
                    0
                } else {
                    GetWindowThreadProcessId(fg, std::ptr::null_mut())
                };
                let target_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
                if fg_tid != 0 && fg_tid != cur_tid {
                    AttachThreadInput(cur_tid, fg_tid, 1);
                }
                if target_tid != 0 && target_tid != cur_tid {
                    AttachThreadInput(cur_tid, target_tid, 1);
                }
                BringWindowToTop(hwnd);
                SetForegroundWindow(hwnd);
                if target_tid != 0 && target_tid != cur_tid {
                    AttachThreadInput(cur_tid, target_tid, 0);
                }
                if fg_tid != 0 && fg_tid != cur_tid {
                    AttachThreadInput(cur_tid, fg_tid, 0);
                }
            }
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

#[cfg(not(windows))]
pub fn focus_existing() -> bool {
    false
}
