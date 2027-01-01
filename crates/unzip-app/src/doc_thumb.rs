//! PDF/Word 文档缩略图：优先调用 Windows 系统缩略图组件，失败时本地降级渲染。
use std::path::Path;

/// 用 Windows 资源管理器的系统缩略图接口为 PDF/Word 生成缩略图并保存成 PNG。
/// 只使用本机已安装的缩略图组件，不联网、不额外安装 Office/PDF 渲染库。
#[cfg(windows)]
fn make_shell_document_thumbnail_png(source: &Path, out: &Path, max_px: i32) -> Result<(), String> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, IBindCtx, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF, SIIGBF_RESIZETOFIT,
        SIIGBF_THUMBNAILONLY,
    };

    let wide: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if init.is_err() {
        return Err(crate::i18n::tr("无法初始化系统缩略图组件").to_string());
    }
    let result = (|| -> Result<(), String> {
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR::from_raw(wide.as_ptr()), None::<&IBindCtx>)
                    .map_err(|e| e.to_string())?;
            let flags = SIIGBF(SIIGBF_RESIZETOFIT.0 | SIIGBF_THUMBNAILONLY.0);
            let hbm = factory
                .GetImage(
                    SIZE {
                        cx: max_px,
                        cy: max_px,
                    },
                    flags,
                )
                .map_err(|e| e.to_string())?;
            let mut bm = BITMAP::default();
            let got = GetObjectW(
                HGDIOBJ(hbm.0),
                size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as *mut c_void),
            );
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                let _ = DeleteObject(HGDIOBJ(hbm.0));
                return Err(crate::i18n::tr("系统没有返回缩略图").to_string());
            }
            let w = bm.bmWidth;
            let h = bm.bmHeight;
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: 0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let hdc = GetDC(None);
            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                hdc,
                hbm,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            ReleaseDC(None, hdc);
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            if lines == 0 {
                return Err(crate::i18n::tr("无法读取缩略图").to_string());
            }
            let mut rgba = vec![0u8; bgra.len()];
            for (src, dst) in bgra
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
            if let Some(parent) = out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
            let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
            Ok(())
        }
    })();
    unsafe { CoUninitialize() };
    if result.is_err() {
        let _ = std::fs::remove_file(out);
    }
    result
}

#[cfg(windows)]
fn write_rgba_png(out: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = out.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    Ok(())
}

/// 在后台线程里同步等待 WinRT 异步操作完成。
#[cfg(windows)]
fn wait_winrt<F>(future: F) -> F::Output
where
    F: std::future::IntoFuture,
{
    let mut future = std::pin::pin!(std::future::IntoFuture::into_future(future));
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    loop {
        match std::future::Future::poll(future.as_mut(), &mut cx) {
            std::task::Poll::Ready(value) => return value,
            std::task::Poll::Pending => std::thread::sleep(std::time::Duration::from_millis(5)),
        }
    }
}

/// 把 24/32 位未压缩 BMP 转成 RGBA。
#[cfg(windows)]
fn bmp_to_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if data.len() < 54 || &data[0..2] != b"BM" {
        return Err(crate::i18n::tr("BMP 数据无效").to_string());
    }
    let off = u32::from_le_bytes([data[10], data[11], data[12], data[13]]) as usize;
    let w = i32::from_le_bytes([data[18], data[19], data[20], data[21]]);
    let h_raw = i32::from_le_bytes([data[22], data[23], data[24], data[25]]);
    let bpp = u16::from_le_bytes([data[28], data[29]]);
    let comp = u32::from_le_bytes([data[30], data[31], data[32], data[33]]);
    if comp != 0 || (bpp != 24 && bpp != 32) || w <= 0 || h_raw == 0 {
        return Err(crate::i18n::tr("BMP 格式不支持").to_string());
    }
    let wu = w as u32;
    let hu = h_raw.unsigned_abs();
    let top_down = h_raw < 0;
    let step = bpp as usize / 8;
    let stride = (wu as usize * bpp as usize).div_ceil(32) * 4;
    if off.saturating_add(stride.saturating_mul(hu as usize)) > data.len() {
        return Err(crate::i18n::tr("BMP 数据不完整").to_string());
    }
    let mut rgba = vec![0u8; wu as usize * hu as usize * 4];
    for y in 0..hu as usize {
        let src_y = if top_down { y } else { hu as usize - 1 - y };
        let row = &data[off + src_y * stride..];
        for x in 0..wu as usize {
            let p = &row[x * step..x * step + 3];
            let d = &mut rgba[(y * wu as usize + x) * 4..];
            d[0] = p[2];
            d[1] = p[1];
            d[2] = p[0];
            d[3] = 255;
        }
    }
    Ok((wu, hu, rgba))
}

/// 用 Windows 自带的 Windows.Data.Pdf 渲染 PDF 第一页，不依赖浏览器或第三方 PDF 库。
#[cfg(windows)]
fn make_pdf_thumbnail_png(source: &Path, out: &Path, max_px: i32) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if init.is_err() {
        return Err(crate::i18n::tr("无法初始化系统 PDF 组件").to_string());
    }
    let result = (|| -> Result<(), String> {
        let path_str = source.to_string_lossy().into_owned();
        let hpath = HSTRING::from(path_str.as_str());
        let file =
            wait_winrt(StorageFile::GetFileFromPathAsync(&hpath).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        let doc = wait_winrt(PdfDocument::LoadFromFileAsync(&file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let count = doc.PageCount().map_err(|e| e.to_string())?;
        if count == 0 {
            return Err(crate::i18n::tr("PDF 没有页面").to_string());
        }
        let page = doc.GetPage(0).map_err(|e| e.to_string())?;
        let size = page.Size().map_err(|e| e.to_string())?;
        if !(size.Width > 0.0 && size.Height > 0.0) {
            return Err(crate::i18n::tr("PDF 页面尺寸无效").to_string());
        }
        let max = max_px.max(64) as f32;
        let scale = (max / size.Width).min(max / size.Height);
        let dw = ((size.Width * scale).round() as u32).clamp(1, max as u32);
        let dh = ((size.Height * scale).round() as u32).clamp(1, max as u32);
        let opts = PdfPageRenderOptions::new().map_err(|e| e.to_string())?;
        opts.SetDestinationWidth(dw).map_err(|e| e.to_string())?;
        opts.SetDestinationHeight(dh).map_err(|e| e.to_string())?;
        let stream = InMemoryRandomAccessStream::new().map_err(|e| e.to_string())?;
        wait_winrt(
            page.RenderWithOptionsToStreamAsync(&stream, &opts)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        let len = stream.Size().map_err(|e| e.to_string())?;
        if len == 0 || len > 32 * 1024 * 1024 {
            return Err(crate::i18n::tr("PDF 渲染结果异常").to_string());
        }
        let input = stream.GetInputStreamAt(0).map_err(|e| e.to_string())?;
        let reader = DataReader::CreateDataReader(&input).map_err(|e| e.to_string())?;
        let loaded = wait_winrt(reader.LoadAsync(len as u32).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut bytes = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut bytes).map_err(|e| e.to_string())?;
        let _ = page.Close();
        if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            if let Some(parent) = out.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(out, &bytes).map_err(|e| e.to_string())?;
            Ok(())
        } else if bytes.starts_with(b"BM") {
            let (w, h, rgba) = bmp_to_rgba(&bytes)?;
            write_rgba_png(out, w, h, &rgba)
        } else {
            Err(crate::trf!(
                "PDF 渲染输出格式不支持（{:?}）",
                &bytes[..bytes.len().min(4)]
            ))
        }
    })();
    unsafe { CoUninitialize() };
    if result.is_err() {
        let _ = std::fs::remove_file(out);
    }
    result
}

#[cfg(windows)]
fn decode_xml_entity(ent: &str) -> Option<char> {
    match ent {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let n = if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                let dec = ent.strip_prefix('#')?;
                dec.parse::<u32>().ok()?
            };
            char::from_u32(n)
        }
    }
}

#[cfg(windows)]
fn decode_xml_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp..];
        if let Some(semi) = after.find(';') {
            if let Some(ch) = decode_xml_entity(&after[1..semi]) {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}

/// 从 docx 的 word/document.xml 里抽取正文纯文字（保留段落换行和表格分列）。
#[cfg(windows)]
fn extract_docx_text(xml: &str) -> String {
    let mut out = String::new();
    let mut in_t = false;
    let mut pos = 0usize;
    while let Some(rel) = xml[pos..].find('<') {
        let start = pos + rel;
        if in_t && start > pos {
            out.push_str(&decode_xml_text(&xml[pos..start]));
        }
        let Some(rel_end) = xml[start..].find('>') else {
            break;
        };
        let end = start + rel_end;
        let raw_tag = &xml[start + 1..end];
        let closing = raw_tag.starts_with('/');
        let body = if closing { &raw_tag[1..] } else { raw_tag };
        let name = body
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        if closing {
            match name {
                "w:t" => in_t = false,
                "w:p" | "w:tr" => out.push('\n'),
                _ => {}
            }
        } else {
            match name {
                "w:t" => in_t = true,
                "w:tab" | "w:ptab" => out.push('\t'),
                "w:br" | "w:cr" => out.push('\n'),
                _ => {}
            }
        }
        pos = end + 1;
    }
    let mut lines: Vec<String> = Vec::new();
    let normalized = out.replace("\r\n", "\n").replace('\r', "\n");
    for line in normalized.split('\n') {
        let line = line.trim().to_string();
        if line.is_empty() {
            if !lines.is_empty() && lines.last().map(|l| !l.is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
        } else {
            lines.push(line);
        }
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(windows)]
fn docx_plain_text(source: &Path) -> Result<String, String> {
    use std::io::Read;
    let file = std::fs::File::open(source).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let names: Vec<String> = archive
        .file_names()
        .filter_map(|n| n.ok())
        .map(|n| n.into_owned())
        .collect();
    let target = names
        .iter()
        .find(|n| n.eq_ignore_ascii_case("word/document.xml"))
        .or_else(|| {
            names
                .iter()
                .find(|n| n.to_ascii_lowercase().ends_with("document.xml"))
        })
        .cloned()
        .ok_or_else(|| crate::i18n::tr("不是有效的 Word 文档").to_string())?;
    let mut bytes = Vec::new();
    {
        let mut entry = archive.by_name(&target).map_err(|e| e.to_string())?;
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    }
    let xml = String::from_utf8_lossy(&bytes);
    let text = extract_docx_text(&xml);
    if text.trim().is_empty() {
        return Err(crate::i18n::tr("文档里没有可预览的文字").to_string());
    }
    Ok(text)
}

/// 把文字画成一张白底文档页 PNG，作为 docx 的轻量缩略图。
#[cfg(windows)]
fn render_text_page_png(text: &str, out: &Path, w: u32, h: u32) -> Result<(), String> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush, DeleteDC,
        DeleteObject, DrawTextW, FrameRect, GetDC, ReleaseDC, SelectObject, SetBkMode,
        SetTextColor, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_EDITCONTROL, DT_NOPREFIX,
        DT_WORDBREAK, HGDIOBJ, OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    let wi = w as i32;
    let hi = h as i32;
    if wi < 8 || hi < 8 {
        return Err(crate::i18n::tr("页面尺寸无效").to_string());
    }
    unsafe {
        let screen = GetDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: wi,
                biHeight: -hi,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm = match CreateDIBSection(Some(screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(h) => h,
            Err(e) => {
                ReleaseDC(None, screen);
                return Err(e.to_string());
            }
        };
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            ReleaseDC(None, screen);
            return Err(crate::i18n::tr("无法创建绘图页面").to_string());
        }
        let hdc = CreateCompatibleDC(Some(screen));
        let old_bm = SelectObject(hdc, HGDIOBJ(hbm.0));
        {
            let slice = std::slice::from_raw_parts_mut(bits as *mut u8, (wi * hi * 4) as usize);
            slice.fill(255);
        }
        let border = CreateSolidBrush(COLORREF(0x00D6D6D6));
        let border_rc = RECT {
            left: 0,
            top: 0,
            right: wi,
            bottom: hi,
        };
        FrameRect(hdc, &border_rc, border);
        let _ = DeleteObject(HGDIOBJ(border.0));
        let hfont = CreateFontW(
            -22,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        );
        let old_font = SelectObject(hdc, HGDIOBJ(hfont.0));
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00222222));
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut text_rc = RECT {
            left: 30,
            top: 30,
            right: wi - 30,
            bottom: hi - 30,
        };
        let flags = DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_NOPREFIX.0 | DT_EDITCONTROL.0);
        let _ = DrawTextW(hdc, &mut wide, &mut text_rc, flags);
        let mut rgba = vec![0u8; (wi * hi * 4) as usize];
        {
            let src = std::slice::from_raw_parts(bits as *const u8, (wi * hi * 4) as usize);
            for (s, d) in src
                .as_chunks::<4>()
                .0
                .iter()
                .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        SelectObject(hdc, old_font);
        let _ = DeleteObject(HGDIOBJ(hfont.0));
        SelectObject(hdc, old_bm);
        let _ = DeleteDC(hdc);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        ReleaseDC(None, screen);
        write_rgba_png(out, w, h, &rgba)
    }
}

#[cfg(windows)]
fn make_docx_thumbnail_png(source: &Path, out: &Path, _max_px: i32) -> Result<(), String> {
    let text = docx_plain_text(source)?;
    let mut view: String = text.chars().take(900).collect();
    if text.chars().count() > 900 {
        view.push_str("\n…");
    }
    render_text_page_png(&view, out, 480, 640)
}

/// PDF 用系统自带 PDF 渲染器；docx 用轻量文字排版；旧版 .doc 才回退到系统缩略图组件。
#[cfg(windows)]
pub fn make_document_thumbnail_png(source: &Path, out: &Path, max_px: i32) -> Result<(), String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let result = match ext.as_str() {
        "pdf" => make_pdf_thumbnail_png(source, out, max_px).or_else(|_| {
            let _ = std::fs::remove_file(out);
            make_shell_document_thumbnail_png(source, out, max_px)
        }),
        "docx" => make_docx_thumbnail_png(source, out, max_px).or_else(|_| {
            let _ = std::fs::remove_file(out);
            make_shell_document_thumbnail_png(source, out, max_px)
        }),
        _ => make_shell_document_thumbnail_png(source, out, max_px),
    };
    if result.is_err() {
        let _ = std::fs::remove_file(out);
    }
    result
}

#[cfg(not(windows))]
pub fn make_document_thumbnail_png(
    _source: &Path,
    _out: &Path,
    _max_px: i32,
) -> Result<(), String> {
    Err(crate::i18n::tr("文档缩略图目前只支持 Windows").to_string())
}
