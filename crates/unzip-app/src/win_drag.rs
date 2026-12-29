//! 从 UnzipLite 把文件拖到资源管理器（OLE DoDragDrop + CF_HDROP）。
//!
//! Slint 1.19 没有原生拖出事件，这里在 Rust 侧用 Windows 外壳的数据对象启动拖放。

use std::path::PathBuf;

use windows::core::{implement, BOOL, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, IDataObject, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_MOVE, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ILFindLastID, ILFree, SHCreateDataObject, SHParseDisplayName,
};

#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        // 左键松开即落下；否则继续拖动
        if grfkeystate.0 & 0x0001 == 0 {
            return DRAGDROP_S_DROP;
        }
        HRESULT(0)
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// 把给定路径作为文件拖到资源管理器等 OLE 拖放目标。
pub fn start_drag(paths: &[PathBuf]) -> Result<(), String> {
    if paths.is_empty() {
        return Err("没有可拖出的文件".to_string());
    }
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr.is_ok();
        let result = start_drag_inner(paths);
        if should_uninit {
            CoUninitialize();
        }
        result
    }
}

unsafe fn parse_pidl(path: &std::path::Path) -> Result<*mut ITEMIDLIST, String> {
    let wide: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None)
        .map_err(|e| format!("无法识别要拖动的文件：{e}"))?;
    Ok(pidl)
}

unsafe fn start_drag_inner(paths: &[PathBuf]) -> Result<(), String> {
    // SHCreateDataObject 以「父文件夹 PIDL + 子项 PIDL」创建文件数据对象；
    // 这里所有待拖文件都来自同一目录（压缩包临时目录 / 当前目录多选）。
    let parent_dir = paths
        .first()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .ok_or_else(|| "没有可拖出的文件".to_string())?;
    for p in paths {
        if p.parent() != Some(parent_dir.as_path()) {
            return Err("一次只能拖动同一个文件夹里的文件".to_string());
        }
    }

    let mut parsed: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len() + 1);
    let cleanup = |parsed: &mut Vec<*mut ITEMIDLIST>| {
        for p in parsed.drain(..) {
            if !p.is_null() {
                ILFree(Some(p as *const _));
            }
        }
    };

    let folder_pidl = match parse_pidl(&parent_dir) {
        Ok(p) => p,
        Err(e) => return Err(e),
    };
    parsed.push(folder_pidl);

    let mut children: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
    for path in paths {
        let full = match parse_pidl(path) {
            Ok(p) => p,
            Err(e) => {
                cleanup(&mut parsed);
                return Err(e);
            }
        };
        parsed.push(full);
        children.push(ILFindLastID(full) as *const ITEMIDLIST);
    }

    let data: Result<IDataObject, _> = SHCreateDataObject(
        Some(folder_pidl as *const ITEMIDLIST),
        Some(children.as_slice()),
        None::<&IDataObject>,
    );
    let data = match data {
        Ok(d) => d,
        Err(e) => {
            cleanup(&mut parsed);
            return Err(format!("无法创建拖动数据：{e}"));
        }
    };
    let source: IDropSource = DropSource.into();
    let mut effect = DROPEFFECT_NONE;
    let hr = DoDragDrop(
        &data,
        &source,
        DROPEFFECT_COPY | DROPEFFECT_MOVE,
        &mut effect,
    );
    drop(data);
    cleanup(&mut parsed);

    // 用户按 Esc 取消、拖放完成或放到不支持的位置都算正常结束
    let _ = effect;
    if hr == DRAGDROP_S_DROP || hr == DRAGDROP_S_CANCEL || hr.is_ok() {
        Ok(())
    } else {
        Err(format!("拖动没有完成（0x{:08X}）", hr.0 as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证外壳数据对象确实能给资源管理器提供 CF_HDROP 文件列表。
    #[test]
    fn shell_data_object_provides_hdrop() {
        use windows::Win32::System::Com::{
            FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
        };
        use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP};
        use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

        let path = std::env::temp_dir().join("unziplite_drag_test.txt");
        std::fs::write(&path, b"hi").unwrap();
        unsafe {
            assert!(CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok());
            let full = parse_pidl(&path).unwrap();
            let parent_pidl = parse_pidl(path.parent().unwrap()).unwrap();
            let child = ILFindLastID(full) as *const ITEMIDLIST;
            let arr = [child];
            let data: IDataObject = SHCreateDataObject(
                Some(parent_pidl as *const ITEMIDLIST),
                Some(&arr),
                None::<&IDataObject>,
            )
            .unwrap();
            let fmt = FORMATETC {
                cfFormat: CF_HDROP.0,
                ptd: std::ptr::null_mut(),
                dwAspect: 1, // DVASPECT_CONTENT
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            };
            let mut medium: STGMEDIUM = data.GetData(&fmt as *const _).unwrap();
            let hdrop = medium.u.hGlobal;
            let hdrop = HDROP(hdrop.0 as *mut core::ffi::c_void);
            let count = DragQueryFileW(hdrop, 0xFFFFFFFF, None);
            assert_eq!(count, 1);
            let mut buf = vec![0u16; 260];
            let n = DragQueryFileW(hdrop, 0, Some(&mut buf));
            let got = String::from_utf16_lossy(&buf[..n as usize]);
            assert!(got.ends_with("unziplite_drag_test.txt"), "got {got}");
            ReleaseStgMedium(&mut medium as *mut _);
            ILFree(Some(full as *const _));
            ILFree(Some(parent_pidl as *const _));
            let _ = std::fs::remove_file(&path);
        }
    }
}