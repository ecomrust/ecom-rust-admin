use std::collections::HashMap;
use std::sync::OnceLock;

/// Looks up English copy. A missing key shows the key itself.
pub fn t(key: &'static str) -> &'static str {
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    EN.get_or_init(|| {
        serde_json::from_str(include_str!("locales/en.json")).expect("valid locale bundle")
    })
    .get(key)
    .map_or(key, String::as_str)
}

/// "1 item" or "N items".
pub fn items(count: usize) -> String {
    let unit = if count == 1 {
        t("count.item")
    } else {
        t("count.items")
    };
    format!("{count} {unit}")
}
