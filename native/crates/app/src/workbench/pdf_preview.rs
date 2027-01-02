//! Native Windows PDF Preview (no WebView2, no Bun): renders PDF pages via the built-in
//! `Windows.Data.Pdf` WinRT API into BGRA `gpui::RenderImage` buffers with page and zoom controls.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use gpui::{Context, Div, RenderImage, div, img, prelude::*, px};

use super::Workbench;

type CacheKey = (PathBuf, u64, Option<SystemTime>, u32, u32);
type RenderedPage = (Arc<RenderImage>, f32, f32, u32);

thread_local! {
    static PDF_STATE: RefCell<HashMap<PathBuf, (u32, u32)>> = RefCell::new(HashMap::new());
    static PDF_CACHE: RefCell<HashMap<CacheKey, RenderedPage>> = RefCell::new(HashMap::new());
    static LAST_WHEEL_FLIP: RefCell<Option<Instant>> = const { RefCell::new(None) };
}

const WHEEL_FLIP_COOLDOWN: Duration = Duration::from_millis(180);

const MIN_ZOOM: u32 = 50;
const MAX_ZOOM: u32 = 250;
const ZOOM_STEP: u32 = 25;
const MAX_RASTER_DIM: f32 = 2400.;

pub(super) fn is_pdf_path(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn view_state(path: &Path) -> (u32, u32) {
    PDF_STATE.with(|state| state.borrow().get(path).copied().unwrap_or((0, 100)))
}

fn set_view_state(path: &Path, page: u32, zoom: u32) {
    PDF_STATE.with(|state| {
        state.borrow_mut().insert(path.to_path_buf(), (page, zoom.clamp(MIN_ZOOM, MAX_ZOOM)));
    });
}

fn load_page(path: &Path, page_index: u32, zoom_pct: u32) -> Result<(RenderedPage, u32), String> {
    let meta = std::fs::metadata(path).map_err(|err| format!("Failed to read PDF metadata: {err}"))?;
    let mtime = meta.modified().ok();
    let len = meta.len();
    let key = (path.to_path_buf(), len, mtime, page_index, zoom_pct);
    if let Some(cached) = PDF_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        let clamped = page_index.min(cached.3.saturating_sub(1));
        return Ok((cached, clamped));
    }
    let (rendered, clamped) = render_page_platform(path, page_index, zoom_pct)?;
    PDF_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(key, rendered.clone());
        if clamped != page_index {
            cache.insert((path.to_path_buf(), len, mtime, clamped, zoom_pct), rendered.clone());
        }
    });
    Ok((rendered, clamped))
}

#[cfg(target_os = "windows")]
fn render_page_platform(path: &Path, page_index: u32, zoom_pct: u32) -> Result<(RenderedPage, u32), String> {
    let path = path.to_path_buf();
    std::thread::spawn(move || render_page_windows(&path, page_index, zoom_pct))
        .join()
        .map_err(|_| "PDF renderer thread panicked".to_owned())?
}

#[cfg(target_os = "windows")]
fn render_page_windows(path: &Path, page_index: u32, zoom_pct: u32) -> Result<(RenderedPage, u32), String> {
    use image::Frame;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

    let com_hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _guard = ComGuard(com_hr.is_ok());

    let bytes = std::fs::read(path).map_err(|err| format!("Failed to read PDF file: {err}"))?;
    let input_stream = InMemoryRandomAccessStream::new().map_err(|err| format!("WinRT stream error: {err}"))?;
    let writer = DataWriter::CreateDataWriter(&input_stream).map_err(|err| format!("DataWriter error: {err}"))?;
    writer.WriteBytes(&bytes).map_err(|err| format!("WriteBytes error: {err}"))?;
    writer.StoreAsync().and_then(|op| op.join()).map_err(|err| format!("StoreAsync error: {err}"))?;
    writer.DetachStream().map_err(|err| format!("DetachStream error: {err}"))?;
    input_stream.Seek(0).map_err(|err| format!("Seek error: {err}"))?;

    let doc = PdfDocument::LoadFromStreamAsync(&input_stream)
        .and_then(|op| op.join())
        .map_err(|err| format!("Unable to open PDF: {err}"))?;
    let page_count = doc.PageCount().map_err(|err| format!("PageCount error: {err}"))?;
    if page_count == 0 {
        return Err("PDF contains no pages".to_owned());
    }
    let clamped_page = page_index.min(page_count - 1);
    let page = doc.GetPage(clamped_page).map_err(|err| format!("GetPage error: {err}"))?;
    let size = page.Size().map_err(|err| format!("Page Size error: {err}"))?;
    if size.Width <= 0. || size.Height <= 0. {
        return Err("PDF page has invalid dimensions".to_owned());
    }

    let zoom = zoom_pct as f32 / 100.;
    let disp_w = (size.Width * zoom).round().max(1.);
    let disp_h = (size.Height * zoom).round().max(1.);

    let mut scale = zoom * 1.5;
    let max_dim = (size.Width * scale).max(size.Height * scale);
    if max_dim > MAX_RASTER_DIM {
        scale *= MAX_RASTER_DIM / max_dim;
    }
    let px_w = (size.Width * scale).round().max(1.) as u32;
    let px_h = (size.Height * scale).round().max(1.) as u32;

    let options = PdfPageRenderOptions::new().map_err(|err| format!("RenderOptions error: {err}"))?;
    options.SetDestinationWidth(px_w).map_err(|err| format!("SetDestinationWidth error: {err}"))?;
    options.SetDestinationHeight(px_h).map_err(|err| format!("SetDestinationHeight error: {err}"))?;

    let out_stream = InMemoryRandomAccessStream::new().map_err(|err| format!("Output stream error: {err}"))?;
    page.RenderWithOptionsToStreamAsync(&out_stream, &options)
        .and_then(|op| op.join())
        .map_err(|err| format!("Failed to render PDF page: {err}"))?;

    let len = out_stream.Size().map_err(|err| format!("Output size error: {err}"))?;
    out_stream.Seek(0).map_err(|err| format!("Output seek error: {err}"))?;
    let len_u32 = u32::try_from(len).map_err(|_| "Rendered PDF page is too large".to_owned())?;
    let reader = DataReader::CreateDataReader(&out_stream).map_err(|err| format!("DataReader error: {err}"))?;
    reader.LoadAsync(len_u32).and_then(|op| op.join()).map_err(|err| format!("LoadAsync error: {err}"))?;
    let mut png_bytes = vec![0u8; len_u32 as usize];
    reader.ReadBytes(&mut png_bytes).map_err(|err| format!("ReadBytes error: {err}"))?;

    let mut buffer = image::load_from_memory_with_format(&png_bytes, image::ImageFormat::Png)
        .map_err(|err| format!("Failed to decode rendered page: {err}"))?
        .into_rgba8();
    // RenderImage expects BGRA pixel order.
    for pixel in buffer.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let render_image = Arc::new(RenderImage::new([Frame::new(buffer)]));
    Ok(((render_image, disp_w, disp_h, page_count), clamped_page))
}

#[cfg(not(target_os = "windows"))]
fn render_page_platform(_path: &Path, _page_index: u32, _zoom_pct: u32) -> Result<(RenderedPage, u32), String> {
    Err("PDF preview is currently supported on Windows only".to_owned())
}

impl Workbench {
    pub(super) fn pdf_wheel_page(&mut self, next: bool, cx: &mut Context<Self>) -> bool {
        let Some(editor) = self.editors.pane_editor() else { return false };
        let doc = editor.document();
        if doc.scheme != "file" || !is_pdf_path(&doc.path) {
            return false;
        }
        let now = Instant::now();
        if LAST_WHEEL_FLIP.with(|last| last.borrow().is_some_and(|at| now.duration_since(at) < WHEEL_FLIP_COOLDOWN)) {
            return false;
        }
        let path = doc.path.clone();
        let (page_index, zoom_pct) = view_state(&path);
        let Ok(((_, _, _, page_count), clamped)) = load_page(&path, page_index, zoom_pct) else { return false };
        if page_count == 0 {
            return false;
        }
        let target = if next { (clamped + 1).min(page_count - 1) } else { clamped.saturating_sub(1) };
        if target == clamped {
            return false;
        }
        set_view_state(&path, target, zoom_pct);
        LAST_WHEEL_FLIP.with(|last| *last.borrow_mut() = Some(now));
        self.scrollable_handle("pdf-preview").set_offset(gpui::point(px(0.), px(0.)));
        cx.notify();
        true
    }

    pub(super) fn pdf_preview_body(&self, path: &Path, cx: &mut Context<Self>) -> Div {
        let background = self.color("editor.background");
        let bar_bg = self.color("editorGroupHeader.tabsBackground");
        let border = self.color("editorWidget.border");
        let foreground = self.color("editor.foreground");
        let muted = self.color("descriptionForeground");
        let hover_bg = self.color("toolbar.hoverBackground");

        let (requested_page, zoom_pct) = view_state(path);
        let result = load_page(path, requested_page, zoom_pct);
        let (page_index, page_count) = match &result {
            Ok(((_, _, _, count), clamped)) => (*clamped, *count),
            Err(_) => (0, 0),
        };
        if result.is_ok() && page_index != requested_page {
            set_view_state(path, page_index, zoom_pct);
        }

        let file_name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let size_label = std::fs::metadata(path).map(|meta| crate::liteedit::format_size(meta.len())).unwrap_or_default();

        let button = |id: &'static str, label: &'static str, enabled: bool, next_page: u32, next_zoom: u32, cx: &mut Context<Self>| {
            let p = path.to_path_buf();
            div()
                .id(id)
                .px(px(8.))
                .py(px(2.))
                .rounded(px(3.))
                .text_size(px(12.))
                .text_color(if enabled { foreground } else { muted })
                .when(enabled, |el| el.cursor_pointer().hover(move |s| s.bg(hover_bg)).on_click(cx.listener(move |workbench, _, _, cx| {
                    let page_changed = next_page != page_index;
                    set_view_state(&p, next_page, next_zoom);
                    if page_changed {
                        workbench.scrollable_handle("pdf-preview").set_offset(gpui::point(px(0.), px(0.)));
                    }
                    cx.notify();
                })))
                .child(label)
        };

        let can_prev = page_count > 0 && page_index > 0;
        let can_next = page_count > 0 && page_index + 1 < page_count;
        let can_zoom_out = zoom_pct > MIN_ZOOM;
        let can_zoom_in = zoom_pct < MAX_ZOOM;

        let prev_btn = button("pdf-prev", "Prev", can_prev, page_index.saturating_sub(1), zoom_pct, cx);
        let next_btn = button("pdf-next", "Next", can_next, (page_index + 1).min(page_count.saturating_sub(1)), zoom_pct, cx);
        let zoom_out_btn = button("pdf-zoom-out", "-", can_zoom_out, page_index, zoom_pct.saturating_sub(ZOOM_STEP), cx);
        let zoom_in_btn = button("pdf-zoom-in", "+", can_zoom_in, page_index, (zoom_pct + ZOOM_STEP).min(MAX_ZOOM), cx);
        let reset_btn = button("pdf-zoom-reset", "100%", zoom_pct != 100, page_index, 100, cx);

        let page_label = if page_count > 0 { format!("Page {} / {page_count}", page_index + 1) } else { "Page - / -".to_owned() };
        let toolbar = div()
            .flex_none()
            .h(px(34.))
            .w_full()
            .px(px(12.))
            .bg(bar_bg)
            .border_b_1()
            .border_color(border)
            .flex()
            .items_center()
            .gap(px(6.))
            .child(prev_btn)
            .child(div().text_size(px(12.)).text_color(foreground).px(px(4.)).child(page_label))
            .child(next_btn)
            .child(div().w(px(1.)).h(px(16.)).bg(border).mx(px(4.)))
            .child(zoom_out_btn)
            .child(div().text_size(px(12.)).text_color(foreground).min_w(px(38.)).text_center().child(format!("{zoom_pct}%")))
            .child(zoom_in_btn)
            .child(reset_btn)
            .child(div().ml_auto().text_size(px(12.)).text_color(muted).child(format!("{file_name}  •  {size_label}")));

        let viewport_child = match result {
            Ok(((render_image, disp_w, disp_h, _), _)) => div()
                .p(px(2.))
                .border_1()
                .border_color(border)
                .bg(gpui::rgb(0xffffff))
                .child(img(render_image).w(px(disp_w)).h(px(disp_h))),
            Err(message) => div().p(px(24.)).text_size(px(13.)).text_color(muted).child(message),
        };

        let content = div()
            .id("pdf-preview-scroll")
            .w_full()
            .min_h_full()
            .p(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .child(viewport_child);
        let scroll = self.scrollable("pdf-preview", None, content, cx).flex_1().min_h_0().w_full();
        div().flex_1().min_h_0().w_full().flex().flex_col().bg(background).child(toolbar).child(scroll)
    }
}
