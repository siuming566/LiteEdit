//! The proxy requests of MainThreadWorkspace: `$loadCertificates` (requestService.ts `loadCertificates`, the macOS
//! keychain certificates proxyResolver.ts adds to the host's TLS connections), `$resolveProxy` and
//! `$lookupKerberosAuthorization` (exthost::request), and `$lookupAuthorization` (auth.ts `ProxyAuthService`:
//! credentials for a proxy that answered 407, with window.ts's proxy login dialog).

use std::collections::{HashMap, HashSet, VecDeque};

use base64::Engine;
use futures::channel::oneshot;
use gpui::{Context, Window};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Workbench;
use super::dialog_view::{CustomDialog, DialogButton, DialogInput, DialogResult};
use crate::commands::Outcome;


/// `ProxyAuthService`'s memory between requests, per auth info hash.
#[derive(Default)]
pub struct ProxyAuth {
    /// The configured credentials last answered and whether the proxy rejected them (`configuredCredentialsStates`).
    configured: HashMap<String, (String, bool)>,
    /// `sessionCredentials`: what the login dialog or the stored credentials last answered.
    session: HashMap<String, Credentials>,
    /// `cancelledAuthInfoHashes`: a login cancelled once shows no dialog again.
    cancelled: HashSet<String>,
    /// `pendingProxyResolves`: the requests answered when the login of their auth info ends.
    pending: HashMap<String, Vec<oneshot::Sender<Result<Value, Value>>>>,
    /// `currentDialog`'s chain: one login dialog at a time, the shown one first.
    logins: VecDeque<Login>,
}

struct Login {
    auth_info: Value,
    key: String,
    stored: Option<Credentials>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

/// What `doResolveProxyCredentials` does for a request: answer at once, or ask with the login dialog.
#[derive(Debug, PartialEq)]
pub enum Resolution {
    Answer(Option<Credentials>),
    AskUser { stored: Option<Credentials> },
}

impl Workbench {






}




/// auth.ts's `proxy-credentials://<hash>` entries, encrypted with safeStorage in application storage upstream: Keychain
/// items here, as the secret storage keeps its secrets (port/notes.md).
#[cfg(all(target_os = "macos", not(test)))]
mod stored_credentials {
    use super::Credentials;

    const SERVICE: &str = "Code - OSS Proxy Credentials";
    /// errSecItemNotFound.
    const ITEM_NOT_FOUND: i32 = -25300;

    pub fn read(key: &str) -> Result<Option<Credentials>, String> {
        match security_framework::passwords::get_generic_password(SERVICE, key) {
            Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|error| error.to_string()),
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn write(key: &str, credentials: &Credentials) -> Result<(), String> {
        let bytes = serde_json::to_vec(credentials).map_err(|error| error.to_string())?;
        security_framework::passwords::set_generic_password(SERVICE, key, &bytes).map_err(|error| error.to_string())
    }

    pub fn delete(key: &str) -> Result<(), String> {
        match security_framework::passwords::delete_generic_password(SERVICE, key) {
            Err(error) if error.code() != ITEM_NOT_FOUND => Err(error.to_string()),
            _ => Ok(()),
        }
    }
}

/// Tests keep the stored credentials in memory, so the login keychain is never touched; Linux does too, as its secret
/// storage does.
#[cfg(any(test, not(target_os = "macos")))]
mod stored_credentials {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use super::Credentials;

    thread_local! {
        static STORED: RefCell<HashMap<String, Credentials>> = RefCell::default();
    }



}








#[cfg(test)]
mod tests {
    use super::*;

    fn info(realm: &str, attempt: u64) -> Value {
        json!({ "isProxy": true, "scheme": "basic", "host": "127.0.0.1", "port": 8080, "realm": realm, "attempt": attempt })
    }

    fn workbench(cx: &mut gpui::TestAppContext) -> (gpui::Entity<Workbench>, &mut gpui::VisualTestContext) {
        let app_root = std::path::Path::new(env!("VSCODE_SRC")).to_path_buf();
        let theme = crate::theme::load_theme(&[exthost::scan::scan_extension(&app_root.join("extensions/theme-defaults"), true).unwrap()], "Dark Modern").unwrap();
        let (sender, _messages) = std::sync::mpsc::channel();
        cx.add_window_view(|_, cx| Workbench::new(theme, app_root.clone(), None, crate::languages::Languages::new(&[]), crate::default_settings(), crate::host_sync::HostSync::new(sender), cx))
    }

    /// requestService.ts `resolveProxy` behind `MainThreadWorkspace.$resolveProxy`: the host's request answers with
    /// the system's PAC result for the URL.
    #[gpui::test]
    fn the_host_request_resolves_the_proxy(cx: &mut gpui::TestAppContext) {
        let (workbench, cx) = workbench(cx);
        let url = "https://example.com/";
        let request = exthost::session::ForwardedRequest { req: 1, proxy: "MainThreadWorkspace", method: "$resolveProxy".into(), args: vec![json!(url)] };
        let Outcome::Pending(mut answer) = workbench.update_in(cx, |workbench, window, cx| workbench.handle_host_request(request, window, cx)) else {
            panic!("the proxy resolves off the UI thread")
        };
        cx.run_until_parked();
        assert_eq!(answer.try_recv().unwrap(), Some(Ok(json!(exthost::request::resolve_proxy(url)))));
    }

    #[gpui::test]
    fn localized_proxy_login_preserves_the_address_and_stored_values(cx: &mut gpui::TestAppContext) {
        let (workbench, cx) = workbench(cx);
        let _pack = crate::nls::test_pack::set(json!({
            "vs/workbench/electron-browser/window": {
                "proxyAuthRequired": "Wymagane uwierzytelnienie",
                "proxyDetail": "Wprowadź dane serwera {0}.",
                "username": "Użytkownik",
                "password": "Hasło",
                "rememberCredentials": "Zapamiętaj dane",
                "loginButton": "&&Zaloguj się"
            },
            "vs/platform/dialogs/common/dialogs": { "cancelButton": "Anuluj" }
        }));
        workbench.update_in(cx, |workbench, window, cx| {
            workbench.proxy_auth.logins.push_back(Login {
                auth_info: info("", 1),
                key: "test".into(),
                stored: Some(Credentials { username: "Username".into(), password: "{0}".into() }),
            });
            workbench.show_proxy_login(window, cx);
            let dialog = &workbench.dialogs[0].dialog;
            assert_eq!(dialog.message, "Wymagane uwierzytelnienie");
            assert_eq!(dialog.detail.as_deref(), Some("Wprowadź dane serwera 127.0.0.1:8080."));
            assert_eq!(dialog.checkbox.as_deref(), Some("Zapamiętaj dane"));
            assert_eq!(dialog.buttons.iter().map(DialogButton::shown_label).collect::<Vec<_>>(), ["Zaloguj się", "Anuluj"]);
            assert_eq!(dialog.cancel, Some(1));
            assert_eq!(dialog.inputs.iter().map(|input| (input.placeholder.as_str(), input.value.as_str(), input.password)).collect::<Vec<_>>(), [("Użytkownik", "Username", false), ("Hasło", "{0}", true)]);
        });
    }

    /// window.ts `vscode:openProxyAuthenticationDialog` and auth.ts `showProxyCredentialsDialog`: the typed
    /// credentials answer every request for the proxy, are remembered, and a cancel answers without a dialog after.
    #[gpui::test]
    fn the_login_dialog_answers_with_the_typed_credentials(cx: &mut gpui::TestAppContext) {
        let (workbench, cx) = workbench(cx);
        workbench.update(cx, |workbench, _| workbench.application_storage.lock().unwrap().set(REMEMBER_CREDENTIALS_KEY, "true".into()));
        let lookup = |attempt| exthost::session::ForwardedRequest { req: 1, proxy: "MainThreadWorkspace", method: "$lookupAuthorization".into(), args: vec![info("", attempt)] };
        let ask = |attempt, cx: &mut gpui::VisualTestContext| match workbench.update_in(cx, |workbench, window, cx| workbench.handle_host_request(lookup(attempt), window, cx)) {
            Outcome::Pending(answer) => answer,
            Outcome::Ready(_) => panic!("the login waits on the dialog"),
        };
        let mut first = ask(1, cx);
        let mut second = ask(1, cx);
        cx.run_until_parked();
        workbench.read_with(cx, |workbench, _| {
            let dialog = &workbench.dialogs[0].dialog;
            assert_eq!(workbench.dialogs.len(), 1, "requests for one proxy share the login");
            assert_eq!((dialog.message.as_str(), dialog.detail.as_deref()), ("Proxy Authentication Required", Some("The proxy 127.0.0.1:8080 requires a username and password.")));
            assert_eq!(dialog.buttons.iter().map(DialogButton::shown_label).collect::<Vec<_>>(), ["Log In", "Cancel"]);
            assert_eq!((dialog.checkbox.as_deref(), dialog.checkbox_checked), (Some("Remember my credentials"), true));
        });
        cx.simulate_input("ann");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("s3cret");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let typed = Credentials { username: "ann".into(), password: "s3cret".into() };
        for answer in [&mut first, &mut second] {
            assert_eq!(answer.try_recv().unwrap(), Some(Ok(credentials_value(Some(&typed)))));
        }
        let key = json!(["basic", "127.0.0.1", 8080]).to_string();
        assert_eq!(stored_credentials::read(&key), Ok(Some(typed.clone())));
        let again = workbench.update_in(cx, |workbench, window, cx| workbench.handle_host_request(lookup(1), window, cx));
        assert!(matches!(again, Outcome::Ready(Ok(ref value)) if *value == credentials_value(Some(&typed))), "the session's credentials answer a first attempt");

        let mut rejected = ask(2, cx);
        cx.run_until_parked();
        let shown = workbench.read_with(cx, |workbench, _| workbench.dialogs[0].inputs.iter().map(|input| input.input.value.clone()).collect::<Vec<_>>());
        assert_eq!(shown, ["ann", "s3cret"], "the dialog shows the session's credentials");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(rejected.try_recv().unwrap(), Some(Ok(Value::Null)));
        let mut after_cancel = ask(2, cx);
        cx.run_until_parked();
        assert_eq!(after_cancel.try_recv().unwrap(), Some(Ok(Value::Null)));
        assert!(workbench.read_with(cx, |workbench, _| workbench.dialogs.is_empty()), "no dialog after a cancel");
    }

    #[test]
    fn extension_tests_read_the_credentials_from_the_realm() {
        let realm = base64::engine::general_purpose::STANDARD.encode(r#"{"username":"testuser","password":"testpassword"}"#);
        let resolve = |info: &Value| resolve_proxy_credentials(&mut ProxyAuth::default(), info, "key", true, "", &|_| None, &mut || None);
        assert_eq!(resolve(&info(&realm, 1)), Resolution::Answer(Some(Credentials { username: "testuser".into(), password: "testpassword".into() })));
        assert_eq!(resolve(&info("", 1)), Resolution::Answer(None));
    }

    #[test]
    fn configured_credentials_answer_until_the_proxy_rejects_them() {
        let mut state = ProxyAuth::default();
        let expected = Resolution::Answer(Some(Credentials { username: "ann".into(), password: "p:w".into() }));
        let proxy = "http://ann:p:w@proxy:3128";
        let mut resolve = |attempt, proxy: &str| resolve_proxy_credentials(&mut state, &info("", attempt), "key", false, proxy, &|_| None, &mut || None);
        assert_eq!(resolve(1, proxy), expected);
        assert_eq!(resolve(1, proxy), expected);
        assert_eq!(resolve(2, proxy), Resolution::AskUser { stored: None }, "rejected: the dialog asks");
        assert_eq!(resolve(1, proxy), Resolution::AskUser { stored: None });
        let changed = "http://ann:new@proxy:3128";
        assert_eq!(resolve(2, changed), Resolution::Answer(Some(Credentials { username: "ann".into(), password: "new".into() })));
        let env = |key: &str| (key == "HTTP_PROXY").then(|| "http://bob@proxy:3128".to_owned());
        assert_eq!(configured_proxy_credentials("", &env), Some(Credentials { username: "bob".into(), password: String::new() }));
        assert_eq!(configured_proxy_credentials("http://proxy:3128", &env), None);
    }

    #[test]
    fn stored_credentials_answer_a_first_attempt_and_fill_the_dialog_after() {
        let mut state = ProxyAuth::default();
        let stored = Credentials { username: "ann".into(), password: "kept".into() };
        let resolve = |attempt, state: &mut ProxyAuth| resolve_proxy_credentials(state, &info("", attempt), "key", false, "", &|_| None, &mut || Some(stored.clone()));
        assert_eq!(resolve(1, &mut state), Resolution::Answer(Some(stored.clone())));
        assert_eq!(state.session.get("key"), Some(&stored), "kept for the session");
        assert_eq!(resolve(2, &mut state), Resolution::AskUser { stored: Some(stored.clone()) });
    }

    #[test]
    fn the_keychain_dump_splits_into_unique_certificates() {
        let a = "-----BEGIN CERTIFICATE-----\nAAA\n-----END CERTIFICATE-----\n";
        let b = "-----BEGIN CERTIFICATE-----\nBBB\n-----END CERTIFICATE-----\n";
        assert_eq!(split_pem_certificates(&format!("{a}{b}{a}")), [a, b]);
        assert!(split_pem_certificates("").is_empty());
    }

    /// A self-signed certificate valid from 2020-01-01 to 2021-01-01.
    const EXPIRED_2021: &str = "-----BEGIN CERTIFICATE-----
MIIBbDCCARKgAwIBAgIUcivtsfK+ZFst+LUbPMc3fAmF+bwwCgYIKoZIzj0EAwIw
HDEaMBgGA1UEAwwRRXhwaXJlZCBUZXN0IFJvb3QwHhcNMjAwMTAxMDAwMDAwWhcN
MjEwMTAxMDAwMDAwWjAcMRowGAYDVQQDDBFFeHBpcmVkIFRlc3QgUm9vdDBZMBMG
ByqGSM49AgEGCCqGSM49AwEHA0IABAPPngxW8ukvVWAh2udx6E2IsabdIzc3qb9m
UhJNyR8yzKUNFva8y7NilKtedkjG3PAMxszfQJCw8lWwr+3bRdSjMjAwMB0GA1Ud
DgQWBBTRnToPdHw+TZMim3ObaMJxJoQ4DzAPBgNVHRMBAf8EBTADAQH/MAoGCCqG
SM49BAMCA0gAMEUCIQChCi8NOMOiM1hEv97D8vnjtc9K/jplWN8XuCJRG6yeMQIg
XacgzMwmcNxJhVsTlz3QCWMOuqFE8HWdmF2uwKaxnW4=
-----END CERTIFICATE-----
";

    #[test]
    fn expired_and_unparsable_certificates_are_dropped() {
        let at = |date: &str| chrono::NaiveDateTime::parse_from_str(date, "%Y-%m-%d %H:%M:%S").unwrap();
        let broken = "-----BEGIN CERTIFICATE-----\nAAA\n-----END CERTIFICATE-----\n";
        let dump = format!("{EXPIRED_2021}{broken}");
        assert_eq!(unexpired_certificates(&dump, at("2020-12-31 23:59:59")), [EXPIRED_2021]);
        assert!(unexpired_certificates(&dump, at("2021-01-01 00:00:00")).is_empty());
    }
}
