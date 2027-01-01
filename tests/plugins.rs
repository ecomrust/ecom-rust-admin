mod common;

use std::collections::BTreeMap;

use ecom_dashboard_core::Permissions;
use ecom_rust_admin::settings::visible;
use ecom_rust_admin::settings_plugins::{
    StorePlugin, approval_of, capability_body, capability_rows, detail_view, enable_allowed,
    plugin_rows, schema_request,
};
use leptos::prelude::*;
use serde_json::json;

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

fn plugin(status: &str, version_status: &str) -> StorePlugin {
    serde_json::from_value(json!({
        "plugin": "acme.desk",
        "name": "Acme desk",
        "version": "1.0.0",
        "version_status": version_status,
        "status": status,
        "active_version": "1.0.0",
        "standby_version": null,
        "capabilities": [
            { "kind": "storage", "value": "true", "status": "requested" },
            { "kind": "http", "value": "api.acme.example", "status": "requested" }
        ],
        "config": { "token": "********", "note": "front" },
        "revision": 3,
        "secret_keys": ["token"],
        "internal_keys": ["hidden"],
        "config_schema": {
            "type": "object",
            "properties": {
                "note": { "type": "string", "title": "Note" },
                "token": { "type": "string", "title": "Token" },
                "hidden": { "type": "string", "title": "Hidden" }
            }
        }
    }))
    .unwrap()
}

#[test]
fn plugins_settings_entry_visible() {
    let shown = visible(&perms(&["read_plugins"]));
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].0, "Developer");
    assert_eq!(shown[0].1, [("settings/plugins", "Plugins")]);
    assert!(visible(&perms(&["read_orders"])).is_empty());
}

#[test]
fn plugins_list_shows_status() {
    let html = Owner::new().with(|| {
        plugin_rows(vec![plugin("disabled", "pending_approval")], &|path| {
            format!("/admin/s1/{path}")
        })
        .to_html()
    });
    for text in [
        "Acme desk",
        "acme.desk",
        "1.0.0",
        "Pending approval",
        "Disabled",
        "Requested",
        r#"href="/admin/s1/settings/plugins/acme.desk""#,
    ] {
        assert!(html.contains(text), "{text} missing in {html}");
    }
    assert_eq!(approval_of(&plugin("disabled", "pending_approval")), "requested");
}

#[test]
fn plugins_detail_capability_radios() {
    let row = plugin("disabled", "pending_approval");
    let html = Owner::new().with(|| detail_view(row.clone(), true).to_html());
    assert!(html.contains("Grant this capability"), "{html}");
    assert!(html.contains("Deny this capability"), "{html}");
    assert!(!html.contains("checked"), "{html}");
    let mut choices = BTreeMap::new();
    assert!(capability_body(&row, &choices).is_none());
    choices.insert("storage:true".into(), "granted".into());
    choices.insert("http:api.acme.example".into(), "denied".into());
    let body = capability_body(&row, &choices).unwrap();
    assert_eq!(body["decisions"][0]["status"], "granted");
    assert_eq!(body["decisions"][1]["status"], "denied");
    let radios = Owner::new().with(|| {
        capability_rows(&row, true, leptos::prelude::RwSignal::new(BTreeMap::new())).to_html()
    });
    assert!(radios.contains("type=\"radio\""));
}

#[test]
fn plugins_enable_blocked_until_active() {
    let pending = plugin("disabled", "pending_approval");
    assert!(!enable_allowed(&pending));
    let html = Owner::new().with(|| detail_view(pending, true).to_html());
    assert!(html.contains("Approve every requested capability before enabling this plugin."));
    assert!(!html.contains("Enable plugin"));

    let mut active = plugin("disabled", "active");
    for row in &mut active.capabilities {
        row.status = "granted".into();
    }
    assert!(enable_allowed(&active));
    let html = Owner::new().with(|| detail_view(active, true).to_html());
    assert!(html.contains("Enable plugin"));
}

#[test]
fn plugins_schema_omits_blank_secret() {
    let row = plugin("enabled", "active");
    let mut values = BTreeMap::new();
    values.insert("note".into(), "front".into());
    values.insert("token".into(), "".into());
    let body = schema_request(&row, &values, &BTreeMap::new());
    assert_eq!(body["config"]["note"], "front");
    assert!(body.get("secrets").is_none(), "{body}");
    values.insert("token".into(), "s3cret".into());
    let body = schema_request(&row, &values, &BTreeMap::new());
    assert_eq!(body["secrets"]["token"], "s3cret");
    assert!(body["config"].get("token").is_none());
    assert!(body["config"].get("hidden").is_none());
}

#[test]
fn plugins_readonly_masks_secrets() {
    let mut row = plugin("enabled", "active");
    for cap in &mut row.capabilities {
        cap.status = "granted".into();
    }
    let html = Owner::new().with(|| detail_view(row, false).to_html());
    assert!(html.contains("********"), "{html}");
    assert!(!html.contains("Save plugin settings"), "{html}");
    assert!(!html.contains("Enable plugin"), "{html}");
    assert!(!html.contains("Grant this capability"), "{html}");
}
