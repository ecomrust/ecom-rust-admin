mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_store::{Loaded, StoreForm, can_write, load};
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

fn run(body: impl FnOnce(&Fake, StoreClient)) {
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        body(&fake, client.store("s1"));
    });
}

fn store() -> Value {
    json!({
        "name": "Fern Goods",
        "timezone": "UTC",
        "storefront_url": null,
        "sender_email": null,
        "support_email": null,
        "send_customer_emails": true,
        "reservation_hold_minutes": 10,
        "lock_version": 3,
        "tax_inclusive": false,
        "return_window_days": 30
    })
}

fn market(days: Value) -> Value {
    json!({
        "id": "m1",
        "name": "Default",
        "currency": "USD",
        "is_default": true,
        "tax_inclusive": false,
        "default_country_code": "US",
        "return_window_days": days
    })
}

fn loaded() -> Loaded {
    Loaded {
        store: serde_json::from_value(store()).unwrap(),
        market: serde_json::from_value(market(json!(30))).unwrap(),
    }
}

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

#[test]
fn only_settings_writers_change_store_settings() {
    assert!(!can_write(&perms(&["read_settings"])));
    assert!(can_write(&perms(&["read_settings", "write_settings"])));
}

#[test]
fn store_settings_load_from_store_and_default_market() {
    run(|fake, api| {
        fake.reply("GET /store", 200, store());
        fake.reply(
            "GET /markets",
            200,
            json!({ "data": [
                { "id": "m0", "is_default": false, "return_window_days": 7 },
                market(json!(null))
            ] }),
        );
        let loaded = block_on(load(&api)).unwrap();
        assert_eq!(loaded.store.name, "Fern Goods");
        assert_eq!(loaded.store.lock_version, 3);
        assert_eq!(loaded.market.id, "m1");
        assert_eq!(loaded.market.return_window_days, None);
        assert_eq!(fake.keys(), ["GET /store", "GET /markets"]);
        let html = StoreForm::new(&loaded)
            .fields(RwSignal::new(false))
            .to_html();
        assert!(html.contains("Set your store name, time zone, and storefront address."));
        assert!(html.contains(r#"id="store-return""#));
        assert!(html.contains("Leave the return window blank for unlimited returns."));
    });
}

#[test]
fn saving_store_settings_sends_lock_version_and_market_return_window() {
    run(|fake, api| {
        let form = StoreForm::new(&loaded());
        form.name.set("  Renamed  ".into());
        form.timezone.set("Asia/Kolkata".into());
        form.storefront_url.set(" https://shop.example ".into());
        form.sender_email.set("hello@example.com".into());
        form.support_email.set("help@example.com".into());
        form.send_customer_emails.set(false);
        form.hold.set("20".into());
        form.return_window.set("".into());
        fake.reply("PATCH /store", 200, {
            let mut saved = store();
            saved["name"] = json!("Renamed");
            saved["timezone"] = json!("Asia/Kolkata");
            saved["lock_version"] = json!(4);
            saved["return_window_days"] = json!(null);
            saved
        });
        let saved = block_on(form.submit(&api)).unwrap();
        assert_eq!(saved.store.lock_version, 4);
        assert_eq!(saved.market.return_window_days, None);
        assert_eq!(fake.keys(), ["PATCH /store"]);
        assert_eq!(
            fake.bodies("PATCH /store"),
            [json!({
                "name": "Renamed",
                "timezone": "Asia/Kolkata",
                "storefront_url": "https://shop.example",
                "sender_email": "hello@example.com",
                "support_email": "help@example.com",
                "send_customer_emails": false,
                "reservation_hold_minutes": 20,
                "return_window_days": null,
                "lock_version": 3
            })]
        );
    });
}

#[test]
fn blank_storefront_and_emails_are_sent_as_empty_strings() {
    run(|fake, api| {
        let form = StoreForm::new(&loaded());
        form.storefront_url.set("  ".into());
        form.sender_email.set("".into());
        form.support_email.set(" ".into());
        form.return_window.set("14".into());
        let call = form.call().unwrap();
        assert_eq!(call.path, "/store");
        assert_eq!(
            call.body.unwrap(),
            json!({
                "name": "Fern Goods",
                "timezone": "UTC",
                "storefront_url": "",
                "sender_email": "",
                "support_email": "",
                "send_customer_emails": true,
                "reservation_hold_minutes": 10,
                "return_window_days": 14,
                "lock_version": 3
            })
        );
        assert!(fake.keys().is_empty());
    });
}

#[test]
fn uppercase_https_storefront_urls_are_accepted() {
    Owner::new().with(|| {
        let form = StoreForm::new(&loaded());
        form.storefront_url.set("HTTPS://Shop.Example".into());
        let call = form.call().unwrap();
        assert_eq!(call.body.unwrap()["storefront_url"], "HTTPS://Shop.Example");
    });
}

#[test]
fn store_settings_refuse_bad_hold_and_return_window() {
    run(|fake, api| {
        let form = StoreForm::new(&loaded());
        form.hold.set("0".into());
        form.return_window.set("-1".into());
        assert_eq!(block_on(form.submit(&api)), None);
        assert!(fake.keys().is_empty());
        let errors = form.errors.get_untracked();
        assert_eq!(errors["reservation_hold_minutes"], t("store.hold_invalid"));
        assert_eq!(errors["return_window_days"], t("store.return_invalid"));
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("store.save_error"))
        );
    });
}

#[test]
fn stale_store_settings_show_the_reload_copy() {
    run(|fake, api| {
        let form = StoreForm::new(&loaded());
        fake.reply(
            "PATCH /store",
            409,
            json!({ "error": { "code": "stale_object", "message": "store was changed" } }),
        );
        assert_eq!(block_on(form.submit(&api)), None);
        assert_eq!(fake.keys(), ["PATCH /store"]);
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("error.stale_object"))
        );
    });
}
