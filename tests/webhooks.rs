mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_webhooks::{
    Endpoint, GROUPS, WebhookForm, can_write, endpoint_rows, endpoints_path, secret_panel,
};
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

fn run(body: impl FnOnce(&Fake, StoreClient)) {
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        body(&fake, client.store("s1"));
    });
}

fn endpoint() -> Value {
    json!({ "id": "w1", "name": "ERP", "url": "https://erp.example/hook", "status": "active",
        "subscriptions": ["order.*"], "consecutive_failures": 0, "disabled_at": null,
        "disabled_reason": null, "last_delivery_at": null, "recent_delivery_count": 0,
        "recent_failure_count": 0, "created_at": "2026-12-29T10:00:00Z",
        "updated_at": "2026-12-29T10:00:00Z" })
}

fn issued(secret: &str) -> Value {
    let mut body = endpoint();
    body["secret"] = json!(secret);
    body
}

#[test]
fn lists_webhooks() {
    run(|_, _| {
        assert_eq!(endpoints_path(None), "/webhook_endpoints?limit=25");
        assert_eq!(
            endpoints_path(Some("c1")),
            "/webhook_endpoints?limit=25&cursor=c1"
        );
        let first: Endpoint = serde_json::from_value(endpoint()).unwrap();
        let mut bare = first.clone();
        bare.id = "w2".into();
        bare.name = None;
        bare.status = "disabled".into();
        bare.last_delivery_at = Some("2026-12-29T11:00:00Z".into());
        let html = endpoint_rows(vec![first, bare], &|p| format!("/admin/s1/{p}"), "UTC").to_html();
        assert!(html.contains(r#"href="/admin/s1/settings/webhooks/w1""#));
        for text in [
            "ERP",
            "Unnamed webhook",
            "https://erp.example/hook",
            "active",
            "disabled",
            "Last delivery",
            "None",
            "2026-12-29T11:00:00Z",
        ] {
            assert!(html.contains(text), "{text}");
        }
    });
}

#[test]
fn creates_a_webhook_and_returns_its_secret() {
    run(|fake, api| {
        let form = WebhookForm::new();
        assert!(block_on(form.create(&api)).is_none());
        assert_eq!(
            form.errors.get_untracked()["url"],
            "Enter a public HTTPS address."
        );
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("webhooks.save_error"))
        );
        assert!(fake.keys().is_empty());

        form.url.set(" https://erp.example/hook ".into());
        fake.reply("POST /webhook_endpoints", 201, issued("whsec_one"));
        let created = block_on(form.create(&api)).unwrap();
        assert_eq!(created.secret, "whsec_one");
        assert_eq!(created.endpoint.id, "w1");
        assert_eq!(
            fake.bodies("POST /webhook_endpoints")[0],
            json!({ "name": null, "url": "https://erp.example/hook", "subscriptions": [] })
        );

        form.name.set("ERP".into());
        form.toggle("payment.*", true);
        form.toggle("order.*", true);
        form.toggle("return.*", true);
        form.toggle("return.*", false);
        assert_eq!(
            form.call().unwrap().body.unwrap()["subscriptions"],
            json!(["order.*", "payment.*"])
        );

        let html = form.fields(false.into()).to_html();
        assert_eq!(html.matches(r#"type="checkbox""#).count(), GROUPS.len());
        assert!(html.contains("Name (optional)") && html.contains("<legend"));
    });
}

#[test]
fn webhook_refusals_land_on_their_fields() {
    run(|fake, api| {
        let form = WebhookForm::new();
        form.url.set("https://10.0.0.1".into());
        for (status, code, field, copy) in [
            (
                422,
                "invalid_webhook_url",
                "url",
                "Enter a public HTTPS address.",
            ),
            (
                422,
                "blocked_address",
                "url",
                "Enter a public HTTPS address.",
            ),
            (409, "url_taken", "url", t("error.url_taken")),
            (
                422,
                "invalid_subscription",
                "subscriptions",
                "One of the events is not valid. Choose events from the list.",
            ),
        ] {
            fake.reply(
                "POST /webhook_endpoints",
                status,
                json!({ "error": { "code": code, "message": "no", "fields": { field: ["raw"] } } }),
            );
            assert!(block_on(form.create(&api)).is_none());
            assert_eq!(form.errors.get_untracked()[field], copy);
            assert_eq!(
                form.error.get_untracked().as_deref(),
                Some(t("webhooks.save_error"))
            );
        }
        fake.reply(
            "POST /webhook_endpoints",
            403,
            json!({ "error": { "code": "access_denied", "message": "Access denied" } }),
        );
        assert!(block_on(form.create(&api)).is_none());
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("error.webhook_access"))
        );
    });
}

#[test]
fn the_secret_shows_only_while_held() {
    run(|_, _| {
        let secret = RwSignal::new(Some("whsec_one".to_owned()));
        let html = secret_panel(secret).to_html();
        assert!(html.contains("whsec_one") && html.contains("Copy secret"));
        assert!(html.contains("Copy this signing secret now. It will not be shown again."));
        secret.set(None);
        assert!(!secret_panel(secret).to_html().contains("whsec_one"));
    });
}

#[test]
fn only_webhook_writers_change_webhooks() {
    let perms = |keys: &[&str]| Permissions::new(keys.iter().map(|k| k.to_string()));
    assert!(!can_write(&perms(&["read_webhooks"])));
    assert!(can_write(&perms(&["write_webhooks"])));
}
