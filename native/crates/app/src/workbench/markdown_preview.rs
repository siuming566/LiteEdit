//! Native pure-Rust Markdown Preview (no WebView2, no Bun): renders the live text of an open Markdown editor
//! (or the file on disk) using `crate::markdown::parse` and `Workbench::markdown_blocks`.

use std::path::{Path, PathBuf};

use gpui::{Context, Div, Window, div, prelude::*, px};
use serde_json::json;

use super::Workbench;
use super::markdown_view::MarkdownStyle;
use crate::commands::Outcome;
use crate::editor::TextDocument;
use crate::markdown::{MarkdownString, parse};

pub(super) const MARKDOWN_PREVIEW_SCHEME: &str = "markdown-preview";

impl Workbench {
    pub(super) fn register_markdown_preview_commands(&mut self) {
        for (id, to_side) in [("markdown.showPreview", false), ("markdown.showPreviewToSide", true)] {
            self.commands.register(id, move |workbench, _, window, cx| {
                workbench.open_markdown_preview(to_side, window, cx);
                Outcome::done()
            });
        }
    }

    pub(super) fn open_markdown_preview(&mut self, to_side: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editors.pane_editor() else { return };
        let path = editor.document().path.clone();
        if path.as_os_str().is_empty() {
            return;
        }
        if to_side {
            self.activate_column(&json!(super::editor_groups::SIDE_GROUP), Some((MARKDOWN_PREVIEW_SCHEME, &path)));
        }
        if let Some(index) = self.editors.editors.iter().position(|tab| tab.document().is(MARKDOWN_PREVIEW_SCHEME, &path)) {
            self.editors.activate(index);
            self.editors_changed(cx);
            return;
        }
        let document = TextDocument::from_text(
            MARKDOWN_PREVIEW_SCHEME,
            &path,
            "",
            "utf8".into(),
            Some("markdown"),
            &self.languages,
            &self.settings.lock().unwrap(),
        );
        self.editors.open(document, false);
        self.editors_changed(cx);
    }

    pub(super) fn markdown_preview_body(&self, path: &Path, _window: &Window, cx: &mut Context<Self>) -> Div {
        let text = self.markdown_preview_source(path);
        let markdown = MarkdownString {
            value: &text,
            is_trusted: &serde_json::Value::Bool(false),
            support_theme_icons: false,
            support_html: false,
        };
        let blocks = parse(&markdown);
        let foreground = self.color("editor.foreground");
        let link_foreground = self.color("textLink.foreground");
        let code_background = self.theme.color("textCodeBlock.background");
        let background = self.color("editor.background");
        let style = MarkdownStyle {
            font_size: 14.,
            line_height: 22.,
            foreground,
            link_foreground,
            action_handler: None,
            code_foreground: None,
            code_background,
            selectable: false,
            code_font: None,
        };
        let content = div()
            .id("markdown-preview-scroll")
            .w_full()
            .max_w(px(900.))
            .mx_auto()
            .px(px(32.))
            .py(px(24.))
            .text_size(px(14.))
            .text_color(foreground)
            .child(self.markdown_blocks("md-preview", &blocks, style, "markdown", cx));
        let scroll = self.scrollable("markdown-preview", None, content, cx).size_full();
        div().flex_1().min_h_0().w_full().bg(background).child(scroll)
    }

    fn markdown_preview_source(&self, path: &Path) -> String {
        if let Some(model) = self.editors.model("file", path).or_else(|| self.editors.model("untitled", path)) {
            return model.document().lines.join("\n");
        }
        std::fs::read_to_string(path).unwrap_or_default()
    }
}

pub(super) fn preview_tab_name(path: &Path) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| PathBuf::from(path).display().to_string());
    format!("Preview {name}")
}
