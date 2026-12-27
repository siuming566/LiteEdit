//! Native pure-Rust Image Preview (no WebView2, no Bun): renders SVG via GPUI's vector renderer,
//! PNG synchronously via `gpui::RenderImage` (BGRA), and other raster formats via `gpui::img`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use gpui::{Context, Div, RenderImage, div, img, prelude::*, px, svg};
use image::Frame;

use super::Workbench;

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"];
type CacheKey = (PathBuf, u64, Option<SystemTime>);

thread_local! {
    static PNG_CACHE: RefCell<HashMap<CacheKey, (Arc<RenderImage>, u32, u32)>> = RefCell::new(HashMap::new());
}

fn load_png(path: &Path) -> Option<(Arc<RenderImage>, u32, u32)> {
    let meta = std::fs::metadata(path).ok()?;
    let key = (path.to_path_buf(), meta.len(), meta.modified().ok());
    if let Some(cached) = PNG_CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
        return Some(cached);
    }
    let bytes = std::fs::read(path).ok()?;
    let mut buffer = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png).ok()?.into_rgba8();
    let (w, h) = (buffer.width(), buffer.height());
    // RenderImage expects BGRA pixel order.
    for pixel in buffer.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let render_image = Arc::new(RenderImage::new([Frame::new(buffer)]));
    PNG_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 16 {
            cache.clear();
        }
        cache.insert(key, (render_image.clone(), w, h));
    });
    Some((render_image, w, h))
}

pub(super) fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| IMAGE_EXTENSIONS.iter().any(|allowed| ext.eq_ignore_ascii_case(allowed)))
}

impl Workbench {
    pub(super) fn image_preview_body(&self, path: &Path, cx: &mut Context<Self>) -> Div {
        let background = self.color("editor.background");
        let border = self.color("editorWidget.border");
        let foreground = self.color("descriptionForeground");
        let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
        let is_svg = ext.eq_ignore_ascii_case("svg");
        let is_png = ext.eq_ignore_ascii_case("png");
        let size_label = std::fs::metadata(path).map(|meta| crate::liteedit::format_size(meta.len())).unwrap_or_default();
        let file_name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let fit = |w: u32, h: u32| {
            let scale = (640. / w as f32).min(480. / h as f32).min(1.);
            ((w as f32 * scale).round(), (h as f32 * scale).round())
        };
        let (dims_label, media) = if is_svg {
            (
                String::new(),
                div().p(px(12.)).border_1().border_color(border).rounded(px(4.)).child(
                    svg().external_path(path.to_string_lossy().into_owned()).w(px(420.)).h(px(420.)),
                ),
            )
        } else if is_png && let Some((render_image, nat_w, nat_h)) = load_png(path) {
            let (disp_w, disp_h) = fit(nat_w, nat_h);
            (
                format!("  •  {nat_w}×{nat_h}"),
                div().p(px(4.)).border_1().border_color(border).rounded(px(4.)).child(
                    img(render_image).w(px(disp_w)).h(px(disp_h)).object_fit(gpui::ObjectFit::Contain),
                ),
            )
        } else {
            let (nat_w, nat_h) = image::image_dimensions(path).unwrap_or((0, 0));
            let dims = if nat_w > 0 && nat_h > 0 { format!("  •  {nat_w}×{nat_h}") } else { String::new() };
            let (disp_w, disp_h) = if nat_w > 0 && nat_h > 0 { fit(nat_w, nat_h) } else { (320., 240.) };
            (
                dims,
                div().p(px(4.)).border_1().border_color(border).rounded(px(4.)).child(
                    img(path.to_path_buf()).w(px(disp_w)).h(px(disp_h)).object_fit(gpui::ObjectFit::Contain),
                ),
            )
        };
        let caption = div().text_size(px(12.)).text_color(foreground).child(format!("{file_name}  •  {size_label}{dims_label}"));
        let content = div().id("image-preview-scroll").size_full().p(px(24.)).flex().flex_col().items_center().justify_center().gap(px(12.)).child(media).child(caption);
        let scroll = self.scrollable("image-preview", None, content, cx).size_full();
        div().flex_1().min_h_0().w_full().bg(background).child(scroll)
    }
}
