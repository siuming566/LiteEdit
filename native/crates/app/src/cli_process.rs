//! Recognition of unsupported extension CLI requests and manifest helpers.
use crate::argv::ParsedArgs;

pub fn handles(args: &ParsedArgs) -> bool {
    ["install-source", "list-extensions", "install-extension", "uninstall-extension", "update-extensions", "locate-extension"].iter().any(|id| args.flag(id))
}


pub(crate) fn string_list(value: &serde_json::Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(Into::into)).collect()
}
