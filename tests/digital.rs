mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{ClientError, Permissions, StoreClient};
use ecom_rust_admin::editor::{
    AssetForm, DIGITAL_MAX_BYTES, DeliveryOptions, asset_variants, delivery_options, file_refusal,
    remove_asset,
};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::orders::{
    Download, Fulfillment, download_summary, downloads_path, has_downloads, reset_download,
};
use ecom_rust_admin::product_form::ProductForm;
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

fn run(body: impl FnOnce(&Fake, StoreClient)) {
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        body(&fake, client.store("s1"));
    });
}

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

fn profiles() -> Value {
    json!([
        { "id": "ship", "name": "Shipping", "kind": "shipping", "is_default": true },
        { "id": "digi", "name": "Digital", "kind": "digital", "is_default": false },
        { "id": "other", "name": "Freight", "kind": "shipping", "is_default": false }
    ])
}

fn product(profile: Option<&str>) -> Value {
    json!({
        "id": "p1", "name": "Guide", "slug": "guide", "description": null, "status": "draft",
        "category_ids": [], "price": null, "updated_at": "2026-12-29T05:56:10.000Z",
        "delivery_profile_id": profile,
        "variants": [{ "id": "v1", "sku": null, "price": null, "stock": 0, "available_stock": 0,
            "option_value_ids": [] }]
    })
}

#[test]
fn products_save_their_delivery_profile() {
    run(|fake, api| {
        fake.reply("GET /delivery_profiles", 200, json!({ "data": profiles() }));
        let options = block_on(delivery_options(&api, &perms(&["read_products"]))).unwrap();
        assert_eq!(fake.keys(), ["GET /delivery_profiles"]);
        assert!(options.taxes.is_none());
        assert!(options.digital("digi") && !options.digital("ship") && !options.digital(""));
        assert_eq!(options.choose(true, None), "digi");
        assert_eq!(options.choose(false, None), "");
        assert_eq!(options.choose(false, Some("other")), "other");
        assert_eq!(options.choose(false, Some("digi")), "ship");

        let form = ProductForm::new(
            Some(serde_json::from_value(product(None)).unwrap()),
            "USD".into(),
            vec![],
        );
        form.add_variant();
        assert_eq!(
            asset_variants(form),
            [("v1".to_owned(), "Default variant".to_owned())]
        );
        form.remove_variant(1);
        form.delivery_profile.set("digi".into());
        fake.reply("PATCH /products/p1", 200, product(Some("digi")));
        block_on(form.save(&api)).unwrap();
        assert_eq!(
            fake.bodies("PATCH /products/p1"),
            [json!({ "delivery_profile_id": "digi" })]
        );
        assert_eq!(form.delivery_profile.get_untracked(), "digi");

        let new = ProductForm::new(None, "USD".into(), vec![]);
        new.name.set("Guide".into());
        new.delivery_profile.set("digi".into());
        fake.reply("POST /products", 201, product(Some("digi")));
        block_on(new.save(&api)).unwrap();
        assert_eq!(
            fake.bodies("POST /products")[0]["delivery_profile_id"],
            "digi"
        );

        let none = DeliveryOptions::new(None, vec![]);
        assert_eq!(none.choose(true, None), "");
    });
}

#[test]
fn download_files_upload_privately() {
    assert_eq!(file_refusal(DIGITAL_MAX_BYTES), None);
    assert_eq!(
        file_refusal(DIGITAL_MAX_BYTES + 1),
        Some(t("digital.too_large"))
    );
    assert_eq!(file_refusal(0), Some(t("digital.empty_file")));
    run(|fake, api| {
        let form = AssetForm::new();
        assert_eq!(form.check(None), None);
        assert_eq!(form.errors.get_untracked().len(), 2);
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("digital.upload_error"))
        );
        form.variant.set("v1".into());
        form.limit.set("0".into());
        assert_eq!(form.check(Some(3)), None);
        assert!(
            form.errors
                .get_untracked()
                .contains_key("authorized_clicks")
        );
        form.limit.set(String::new());
        assert_eq!(form.check(Some(3)), Some(("v1".into(), None)));
        form.limit.set("5".into());
        let target = form.check(Some(3)).unwrap();

        let file = ("guide.pdf", "application/pdf", &b"pdf"[..]);
        fake.reply(
            "POST /files?visibility=private",
            201,
            json!({ "id": "f1", "filename": "guide.pdf", "content_type": "application/pdf", "byte_size": 3 }),
        );
        fake.drop_next("POST /products/p1/digital_assets");
        assert!(!block_on(form.upload(&api, "p1", target.clone(), file)));
        fake.reply(
            "POST /products/p1/digital_assets",
            201,
            json!({ "id": "a1", "variant_id": "v1", "file_id": "f1", "filename": "guide.pdf",
                "content_type": "application/pdf", "byte_size": 3, "authorized_clicks": 5,
                "authorized_days": null }),
        );
        assert!(block_on(form.upload(&api, "p1", target, file)));
        assert_eq!(
            fake.keys(),
            [
                "POST /files?visibility=private",
                "POST /products/p1/digital_assets",
                "POST /products/p1/digital_assets"
            ]
        );
        let calls = fake.calls.borrow();
        assert_eq!(
            calls[1].header("Idempotency-Key"),
            calls[2].header("Idempotency-Key")
        );
        drop(calls);
        assert_eq!(
            fake.bodies("POST /products/p1/digital_assets")[0],
            json!({ "variant_id": "v1", "file_token": "f1", "authorized_clicks": 5 })
        );
        assert_eq!(form.limit.get_untracked(), "");

        fake.reply(
            "POST /files?visibility=private",
            413,
            json!({ "error": { "code": "request_too_large", "message": "too large" } }),
        );
        assert!(!block_on(form.upload(
            &api,
            "p1",
            ("v1".into(), None),
            file
        )));
        assert_eq!(form.errors.get_untracked()["file"], t("digital.too_large"));

        fake.reply("DELETE /products/p1/digital_assets/a1", 204, Value::Null);
        assert_eq!(block_on(remove_asset(&api, "p1", "a1")), Ok(()));
    });
}

fn link(used: i32) -> Value {
    json!({ "id": "d1", "order_id": "o1", "line_item_id": "l1", "digital_asset_id": "a1",
        "filename": "guide.pdf", "content_type": "application/pdf", "byte_size": 3,
        "access_counter": used, "authorized_clicks": 2, "expires_at": null, "expired": false,
        "access_limit_exceeded": used >= 2, "authorizable": used < 2,
        "token": "secret-token", "download_url": "http://x/secret-token" })
}

fn fulfillment(kind: &str) -> Fulfillment {
    serde_json::from_value(
        json!({ "id": "f1", "number": "1-F1", "status": "unfulfilled",
        "fulfillment_type": kind, "items": [] }),
    )
    .unwrap()
}

#[test]
fn downloads_show_for_digital_orders_and_reset() {
    run(|fake, api| {
        assert_eq!(
            downloads_path("o1"),
            "/digital_links?filter[order_id][eq]=o1"
        );
        let spent: Download = serde_json::from_value(link(2)).unwrap();
        let none = Ok(vec![]);
        assert!(has_downloads(
            Some(&Ok(vec![fulfillment("digital")])),
            Some(&none)
        ));
        assert!(!has_downloads(
            Some(&Ok(vec![fulfillment("shipping")])),
            Some(&none)
        ));
        assert!(!has_downloads(None, Some(&none)));
        assert!(has_downloads(None, Some(&Ok(vec![spent.clone()]))));
        assert!(has_downloads(
            None,
            Some(&Err(ClientError::Network("down".into())))
        ));

        let html = download_summary(&spent, "UTC").to_html();
        assert!(html.contains("2 / 2") && html.contains("limit_reached"));
        assert!(html.contains("Never") && !html.contains("secret-token"));

        fake.reply("POST /digital_links/d1/reset", 200, link(0));
        let fresh = block_on(reset_download(&api, "d1")).unwrap();
        assert_eq!((fresh.used(), fresh.state()), ("0 / 2".into(), "active"));
        fake.reply(
            "POST /digital_links/d1/reset",
            404,
            json!({ "error": { "code": "not_found", "message": "missing" } }),
        );
        assert_eq!(
            block_on(reset_download(&api, "d1")),
            Err(t("downloads.gone").into())
        );
    });
}
