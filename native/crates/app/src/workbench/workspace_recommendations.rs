//! Workspace recommendations actions (extensionsActions.ts, extensionsViews.ts, extensionRecommendationNotificationService.ts):
//! the startup prompt, Install Workspace Recommended Extensions and the two Configure Recommended Extensions commands.

use crate::nls::localize_key;
use std::path::{Path, PathBuf};

use config::json::{ParseOptions, Segment, parse_tree};
use config::json_edit::{FormattingOptions, apply_edits, set_property};
use exthost::stores::ExtensionInfo;
use gpui::{Context, Window};
use serde_json::{Value, json};

use super::Workbench;
use super::model_events::Cursor;
use crate::editor::Reveal;
use crate::commands::Outcome;
use crate::editor::{Position, Selection, VerticalReveal};
use crate::extension_recommendations as recommendations;
use crate::main_thread_quick_open::Owner;
use crate::notifications::{Action, Notification, Run, Severity};
use crate::quick_input::{Entry, Event, Item, Kind, QuickInput, path_label};

/// extensionsFileTemplate.ts `ExtensionsConfigurationInitialContent`.
const EXTENSIONS_CONFIGURATION_INITIAL_CONTENT: &str = "{\n\t// See https://go.microsoft.com/fwlink/?LinkId=827846 to learn about workspace recommendations.\n\t// Extension identifier format: ${publisher}.${name}. Example: vscode.csharp\n\n\t// List of extensions which should be recommended for users of this workspace.\n\t\"recommendations\": [\n\t\t\n\t],\n\t// List of extensions recommended by {product} that should not be recommended for users of this workspace.\n\t\"unwantedRecommendations\": [\n\t\t\n\t]\n}";

impl Workbench {

    pub fn extensions_folder_pick_event(&mut self, id: i64, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Accept(_) => {
                let Some(handle) = self.quick_inputs.get(id).and_then(|input| input.selected_handles().first().copied()) else { return };
                let Some(Owner::ExtensionsFolder(folders)) = self.quick_inputs.owner(id) else { return };
                let folder = folders[handle as usize].clone();
                self.hide_quick_input_by_id(id, window, cx);
                let outcome = self.open_extensions_file(&folder, window, cx);
                super::quick_access::show_failure(localize_key(Some("vs/workbench/contrib/extensions/browser/extensionsActions#configureWorkspaceFolderRecommendedExtensions"), "Configure Recommended Extensions (Workspace Folder)").into(), outcome, window, cx);
            }
            Event::Hide => self.quick_inputs.remove(id),
            _ => {}
        }
    }








    /// `openExtensionsFile`: the folder's extensions.json, created from the template when missing, with the cursor
    /// after the last recommendation.
    fn open_extensions_file(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) -> Outcome {
        let path = config::service::folder_config_dir(folder).join("extensions.json");
        let created = !path.exists();
        if created {
            let written = std::fs::create_dir_all(path.parent().expect("a config dir")).and_then(|()| std::fs::write(&path, EXTENSIONS_CONFIGURATION_INITIAL_CONTENT.replace("{product}", crate::product::name_long())));
            if let Err(error) = written {
                return Outcome::error(crate::nls::localize_args("vs/workbench/contrib/extensions/browser/extensionsActions#OpenExtensionsFile.failed", "Unable to create 'extensions.json' file inside the '.vscode' folder ({0}).", &[&error.to_string()]));
            }
        }
        self.open_at_recommendations(path, &[Segment::Key("recommendations".into())], created, window, cx);
        Outcome::done()
    }




    /// `getSelectionPosition`: after the last entry of the array at `path`, else just inside its bracket.
    fn open_at_recommendations(&mut self, path: PathBuf, json_path: &[Segment], pinned: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        self.open_file(path, pinned, window, cx);
        let tree = parse_tree(&text, &mut Vec::new(), ParseOptions { allow_trailing_comma: true, ..ParseOptions::default() });
        let Some(array) = tree.find(tree.root, json_path) else { return };
        let array = tree.node(array);
        let offset = match array.children.last() {
            Some(&last) => tree.node(last).offset + tree.node(last).length,
            None => array.offset + 1,
        };
        let before = &text[..offset];
        let line_start = before.rfind('\n').map_or(0, |index| index + 1);
        let position = Position::new(before.matches('\n').count(), before[line_start..].chars().count());
        let viewport = self.editors.viewport;
        let Some(editor) = self.editors.active_mut() else { return };
        editor.set_selections(vec![Selection::caret(position)]);
        editor.reveal_range(position, position, VerticalReveal::CenterIfOutsideViewport, viewport);
        self.cursor_position_changed(Cursor { moved: true, source: "api", reveal: Reveal::Nothing }, cx);
        cx.notify();
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::host_sync::HostSync;
    use crate::languages::Languages;
    use crate::theme::load_theme;
    use exthost::scan::scan_extension;
    use gpui::TestAppContext;

    #[gpui::test]
    fn product_distribution_offers_review_once_and_skips_builtins(cx: &mut TestAppContext) {
        let root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let builtin = scan_extension(&root.join("extensions/theme-defaults"), true).unwrap();
        let theme = load_theme(std::slice::from_ref(&builtin), "Dark Modern").unwrap();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, root, None, Languages::new(&[]), crate::default_settings(), HostSync::new(std::sync::mpsc::channel().0), cx));
        workbench.update_in(cx, |workbench, window, cx| {
            let tips = vec![("test".into(), builtin.id.clone()), ("test".into(), "pub.theme".into())];
            workbench.extensions_viewlet.installed.push(builtin);
            let before = workbench.notifications.model.items.len();
            workbench.prompt_product_recommendations(tips.clone(), cx);
            assert_eq!(workbench.notifications.model.items.len(), before + 1);
            let item = &workbench.notifications.model.items[0];
            assert_eq!(item.primary.len(), 1);
            assert_eq!(item.primary[0].run, Run::Command("_extensions.productRecommendations.review".into(), vec![json!("test"), json!("pub.theme")]));
            workbench.close_notification(item.key, window, cx);
            workbench.prompt_product_recommendations(tips, cx);
            assert_eq!(workbench.notifications.model.items.len(), before);
        });
    }
}
