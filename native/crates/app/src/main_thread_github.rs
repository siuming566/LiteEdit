//! The main-thread side of `@vscode/internal-github` (workbench/api/browser/mainThreadGitHub.ts) without sign-in:
//! anonymous clients read public gists through api.github.com (githubTransport.ts headers); account clients need a
//! `github` authentication session, which the port never has, so they fail as an unavailable session does.

use std::collections::HashSet;

use exthost::request::{Request, request};
use futures::channel::oneshot;
use gpui::Context;
use serde_json::{Value, json};

use crate::commands::Outcome;
use crate::workbench::Workbench;


#[derive(Default)]
pub struct GitHubClients {
    anonymous: HashSet<u64>,
}

impl Workbench {
}




#[cfg(test)]
mod tests {
    use super::*;

    /// mainThreadGitHub.ts `github.invalidHandle`, `github.sessionUnavailable` and `github.clientDisposed`.
    #[gpui::test]
    fn client_errors_follow_the_display_language_pack(cx: &mut gpui::TestAppContext) {
        use std::path::Path;

        let _pack = crate::nls::test_pack::set(json!({
            "vs/workbench/api/browser/mainThreadGitHub": {
                "github.invalidHandle": "Der GitHub-Client konnte nicht erstellt werden.",
                "github.sessionUnavailable": "Die ausgewählte GitHub-Sitzung ist für diese Erweiterung nicht verfügbar.",
                "github.clientDisposed": "Der GitHub-Client wurde entsorgt.",
            },
        }));
        let root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let themes = exthost::scan::scan_extension(&root.join("extensions/theme-defaults"), true).unwrap();
        let theme = crate::theme::load_theme(&[themes], "Dark Modern").unwrap();
        let (workbench, cx) = cx.add_window_view(|_, cx| Workbench::new(theme, root, None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(std::sync::mpsc::channel().0), cx));
        let message = |method: &str, cx: &mut gpui::VisualTestContext| {
            workbench.update(cx, |workbench, cx| match workbench.handle_github_request(method, &[json!(7)], cx) {
                crate::commands::Outcome::Ready(Ok(value)) => value["error"]["message"].as_str().unwrap_or_default().to_owned(),
                _ => panic!("a ready error outcome"),
            })
        };
        assert_eq!(message("$getAnonymousClient", cx), "");
        assert_eq!(message("$getAnonymousClient", cx), "Der GitHub-Client konnte nicht erstellt werden.");
        assert_eq!(message("$getClient", cx), "Die ausgewählte GitHub-Sitzung ist für diese Erweiterung nicht verfügbar.");
        assert_eq!(message("$unknown", cx), "Der GitHub-Client wurde entsorgt.");
    }

    #[test]
    fn gists_become_dtos() {
        let gist = json!({ "id": "abc", "html_url": "https://gist.github.com/abc", "files": { "profile.json": { "content": "{}", "encoding": "utf-8", "truncated": false } } });
        assert_eq!(gist_dto(&gist), json!({ "id": "abc", "htmlUrl": "https://gist.github.com/abc", "files": [{ "content": "{}", "isBinary": false, "truncated": false }] }));
    }
}
