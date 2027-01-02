//! Native pure-Rust Image Preview (no WebView2, no Bun): renders SVG via GPUI's vector renderer,
//! PNG synchronously via `gpui::RenderImage` (BGRA), and other raster formats via `gpui::img`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use gpui::{Context, Div, RenderImage, canvas, div, img, prelude::*, px, svg};
use image::Frame;

use super::Workbench;

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"];
const MAX_SMALL_IMAGE_ZOOM: f32 = 3.0;
type CacheKey = (PathBuf, u64, Option<SystemTime>);

thread_local! {
    static PNG_CACHE: RefCell<HashMap<CacheKey, (Arc<RenderImage>, u32, u32)>> = RefCell::new(HashMap::new());
    static VIEWPORT_SIZE: RefCell<(f32, f32)> = const { RefCell::new((960., 640.)) };
}

fn update_viewport(width: f32, height: f32) -> bool {
    if width <= 0. || height <= 0. {
        return false;
    }
    VIEWPORT_SIZE.with(|size| {
        let mut current = size.borrow_mut();
        if (current.0 - width).abs() > 1. || (current.1 - height).abs() > 1. {
            *current = (width, height);
            true
        } else {
            false
        }
    })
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
        let (panel_w, panel_h) = VIEWPORT_SIZE.with(|size| *size.borrow());
        let avail_w = (panel_w - 48.).max(64.);
        let avail_h = (panel_h - 80.).max(64.);
        let fit = |w: u32, h: u32| {
            let scale = (avail_w / w as f32).min(avail_h / h as f32).min(MAX_SMALL_IMAGE_ZOOM);
            ((w as f32 * scale).round().max(1.), (h as f32 * scale).round().max(1.), (scale * 100.).round() as u32)
        };
        let (dims_label, media) = if is_svg {
            let side = avail_w.min(avail_h).round().max(64.);
            (
                String::new(),
                div().p(px(12.)).border_1().border_color(border).rounded(px(4.)).child(
                    svg().external_path(path.to_string_lossy().into_owned()).w(px(side)).h(px(side)),
                ),
            )
        } else if is_png && let Some((render_image, nat_w, nat_h)) = load_png(path) {
            let (disp_w, disp_h, zoom_pct) = fit(nat_w, nat_h);
            (
                format!("  •  {nat_w}×{nat_h}  •  {zoom_pct}%"),
                div().p(px(4.)).border_1().border_color(border).rounded(px(4.)).child(
                    img(render_image).w(px(disp_w)).h(px(disp_h)).object_fit(gpui::ObjectFit::Contain),
                ),
            )
        } else {
            let (nat_w, nat_h) = image::image_dimensions(path).unwrap_or((0, 0));
            let (disp_w, disp_h, dims) = if nat_w > 0 && nat_h > 0 {
                let (w, h, zoom_pct) = fit(nat_w, nat_h);
                (w, h, format!("  •  {nat_w}×{nat_h}  •  {zoom_pct}%"))
            } else {
                (avail_w.min(640.), avail_h.min(480.), String::new())
            };
            (
                dims,
                div().p(px(4.)).border_1().border_color(border).rounded(px(4.)).child(
                    img(path.to_path_buf()).w(px(disp_w)).h(px(disp_h)).object_fit(gpui::ObjectFit::Contain),
                ),
            )
        };
        let caption = div().text_size(px(12.)).text_color(foreground).child(format!("{file_name}  •  {size_label}{dims_label}"));
        let weak = cx.weak_entity();
        let measure = canvas(
            move |bounds, window, cx| {
                if update_viewport(f32::from(bounds.size.width), f32::from(bounds.size.height)) {
                    let weak = weak.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0();
        let content = div().id("image-preview-scroll").size_full().p(px(16.)).flex().flex_col().items_center().justify_center().gap(px(10.)).child(media).child(caption);
        let scroll = self.scrollable("image-preview", None, content, cx).size_full();
        div().relative().flex_1().min_h_0().w_full().bg(background).child(measure).child(scroll)
    }
}
