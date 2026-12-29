mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_payments::{
    MethodForm, Provider, can_write, delete, method, method_details, method_rows, methods,
    providers,
};
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

const WEBHOOK: &str = "https://shop.example/api/v1/webhooks/w1";

fn run(body: impl FnOnce(&Fake, StoreClient)) {
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        body(&fake, client.store("s1"));
    });
}

fn provider_list() -> Value {
    json!({ "data": [
        { "provider": "ecom.payments:offline", "label": "Offline", "secrets": [] },
        { "provider": "ecom.stripe:checkout", "label": "Stripe", "secrets": ["secret_key", "webhook_secret"] },
    ], "meta": { "next_cursor": null, "has_more": false } })
}

fn installed() -> Vec<Provider> {
    serde_json::from_value(provider_list()["data"].clone()).unwrap()
}

fn stripe() -> Value {
    json!({ "id": "p1", "name": "Card", "description": null, "provider": "ecom.stripe:checkout",
        "active": true, "secrets": { "secret_key": "••••mock" }, "webhook_url": WEBHOOK,
        "session_required": true, "storefront_adapter": "redirect" })
}

fn offline() -> Value {
    json!({ "id": "p2", "name": "Cash", "description": "Pay at pickup", "provider": "ecom.payments:offline",
        "active": false, "secrets": {}, "webhook_url": null,
        "session_required": false, "storefront_adapter": "offline" })
}

#[test]
fn lists_methods_with_provider_labels() {
    run(|fake, api| {
        fake.reply("GET /payment_methods", 200, json!({ "data": [] }));
        assert!(block_on(methods(&api)).unwrap().is_empty());
        assert_eq!(fake.keys(), ["GET /payment_methods"]);

        fake.reply(
            "GET /payment_methods",
            200,
            json!({ "data": [stripe(), offline()] }),
        );
        fake.reply("GET /payment_providers", 200, provider_list());
        let rows = block_on(methods(&api)).unwrap();
        let html = method_rows(rows, &|p| format!("/admin/s1/{p}")).to_html();
        assert!(html.contains(r#"href="/admin/s1/settings/payments?edit=p1""#));
        for text in ["Stripe", "Offline", "active", "disabled"] {
            assert!(html.contains(text), "{text}");
        }
    });
}

#[test]
fn creates_offline_and_stripe_methods() {
    run(|fake, api| {
        fake.reply("GET /payment_providers", 200, provider_list());
        let form = MethodForm::new(block_on(providers(&api)).unwrap(), None);
        assert_eq!(block_on(form.submit(&api)), None);
        let errors = form.errors.get_untracked();
        assert!(errors.contains_key("provider") && errors.contains_key("name"));
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("payments.save_error"))
        );

        form.provider.set("ecom.payments:offline".into());
        form.name.set(" Cash ".into());
        form.description.set("Pay at pickup".into());
        form.active.set(false);
        fake.reply("POST /payment_methods", 201, offline());
        assert!(block_on(form.submit(&api)).is_some());
        assert_eq!(
            fake.bodies("POST /payment_methods")[0],
            json!({ "provider": "ecom.payments:offline", "name": "Cash",
                "description": "Pay at pickup", "active": false })
        );

        let form = MethodForm::new(installed(), None);
        form.provider.set("ecom.stripe:checkout".into());
        form.name.set("Card".into());
        assert_eq!(form.call(), None);
        assert_eq!(
            form.errors.get_untracked().keys().collect::<Vec<_>>(),
            ["secret_key"]
        );
        let key = form.secret("secret_key").unwrap();
        key.set("sk test".into());
        assert_eq!(form.call(), None);
        assert_eq!(
            form.errors.get_untracked()["secret_key"],
            t("payments.secret_invalid")
        );

        key.set(" sk_test_local_mock ".into());
        fake.reply("POST /payment_methods", 201, stripe());
        let created = block_on(form.submit(&api)).unwrap();
        assert_eq!(created.webhook_url.as_deref(), Some(WEBHOOK));
        assert_eq!(
            fake.bodies("POST /payment_methods")[1],
            json!({ "provider": "ecom.stripe:checkout", "name": "Card", "description": null,
                "active": true, "secrets": { "secret_key": "sk_test_local_mock" } })
        );
        assert_eq!(key.get_untracked(), "");
    });
}

#[test]
fn server_errors_land_on_their_fields() {
    run(|fake, api| {
        let form = MethodForm::new(installed(), None);
        form.provider.set("ecom.stripe:checkout".into());
        form.name.set("Card".into());
        form.secret("secret_key").unwrap().set("sk_test_x".into());
        fake.reply(
            "POST /payment_methods",
            422,
            json!({ "error": { "code": "validation_error", "message": "invalid",
                "fields": { "secrets": ["secret_key is invalid"] } } }),
        );
        assert_eq!(block_on(form.submit(&api)), None);
        assert_eq!(
            form.errors.get_untracked()["secret_key"],
            "secret_key is invalid"
        );
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("payments.save_error"))
        );

        fake.reply(
            "POST /payment_methods",
            422,
            json!({ "error": { "code": "unknown_provider", "message": "missing" } }),
        );
        assert_eq!(block_on(form.submit(&api)), None);
        assert_eq!(
            form.errors.get_untracked()["provider"],
            t("error.unknown_provider")
        );
    });
}

#[test]
fn edits_never_prefill_secrets_and_keep_blank_ones() {
    run(|fake, api| {
        fake.reply("GET /payment_methods/p1", 200, stripe());
        fake.reply("GET /payment_providers", 200, provider_list());
        let (record, list) = block_on(method(&api, "p1")).unwrap();
        let form = MethodForm::new(list, Some(&record));
        let key = form.secret("secret_key").unwrap();
        let signing = form.secret("webhook_secret").unwrap();
        assert_eq!(key.get_untracked(), "");
        assert_eq!(signing.get_untracked(), "");

        let html = form.fields(RwSignal::new(false)).to_html();
        assert_eq!(html.matches(r#"type="password""#).count(), 2);
        assert!(!html.contains("••••"));
        assert!(!html.contains("payment-provider"));
        assert!(html.contains(WEBHOOK) && html.contains("Copy URL"));
        assert!(html.contains("Secret key") && html.contains("Webhook signing secret"));
        assert!(html.contains(t("payments.secret_kept")));
        assert!(html.contains(t("payments.secret_missing")));

        form.name.set("Cards".into());
        key.set("  ".into());
        signing.set("whsec_local_mock".into());
        fake.reply("PATCH /payment_methods/p1", 200, stripe());
        assert!(block_on(form.submit(&api)).is_some());
        assert_eq!(
            fake.bodies("PATCH /payment_methods/p1")[0],
            json!({ "name": "Cards", "description": null, "active": true,
                "secrets": { "webhook_secret": "whsec_local_mock" } })
        );
        assert_eq!(signing.get_untracked(), "");
    });
}

#[test]
fn delete_explains_open_payments() {
    run(|fake, api| {
        fake.reply(
            "DELETE /payment_methods/p1",
            422,
            json!({ "error": { "code": "payment_method_in_use", "message": "in use" } }),
        );
        assert_eq!(
            block_on(delete(&api, "p1")),
            Err("Payments are still open on this method. Turn it off instead.".into())
        );
        fake.reply("DELETE /payment_methods/p1", 204, Value::Null);
        assert_eq!(block_on(delete(&api, "p1")), Ok(()));
    });
}

#[test]
fn only_settings_writers_change_methods() {
    let perms = |keys: &[&str]| Permissions::new(keys.iter().map(|k| k.to_string()));
    assert!(!can_write(&perms(&["read_settings"])));
    assert!(can_write(&perms(&["read_settings", "write_settings"])));
    run(|fake, api| {
        fake.reply("GET /payment_methods/p1", 200, stripe());
        fake.reply("GET /payment_providers", 200, provider_list());
        let (record, _) = block_on(method(&api, "p1")).unwrap();
        let html = method_details(&record).to_html();
        assert!(html.contains("Stripe") && html.contains("Copy URL"));
        assert!(!html.contains("<input") && !html.contains("Description"));
    });
}
