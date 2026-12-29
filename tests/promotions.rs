mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::api::Context;
use ecom_rust_admin::locale::t;
use ecom_rust_admin::promotions::{
    Promotion, PromotionForm, is_percent, promotion_details, promotion_error, promotion_rows,
    promotions_path, to_local, to_utc,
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

fn context() -> Context {
    Context {
        default_currency: "USD".into(),
        timezone: "UTC".into(),
    }
}

fn promotion() -> Value {
    json!({ "id": "p1", "name": "Spring", "description": null, "kind": "coupon_code",
        "code": "spring", "state": "active", "starts_at": "2026-12-29T05:56:10.123Z",
        "expires_at": null, "usage_limit": 10, "usage_count": 2, "match_policy": "all",
        "can_be_deleted": false,
        "rules": [{ "id": "r1", "kind": "item_total", "config": { "amount_min": "20.00", "operator_min": "gte" } }],
        "actions": [{ "id": "a1", "kind": "order_discount", "position": 0,
            "calculator": { "kind": "flat_rate", "config": { "amount": { "amount": "5.00", "currency": "USD" } } } }] })
}

fn parse(value: Value) -> Promotion {
    serde_json::from_value(value).unwrap()
}

#[test]
fn coupon_and_automatic_promotions_send_one_order_discount() {
    run(|fake, api| {
        let form = PromotionForm::new(None, context());
        assert_eq!(form.call(), None);
        let errors = form.errors.get_untracked();
        for field in ["name", "code", "actions"] {
            assert!(errors.contains_key(field), "{field}");
        }
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("promotion.save_error"))
        );

        form.name.set(" Spring ".into());
        form.code.set("SPRING".into());
        form.value.set("12.5".into());
        form.minimum.set("20".into());
        form.starts.set("2027-01-01T09:30".into());
        form.ends.set("2026-12-31T09:30".into());
        form.limit.set("0".into());
        assert_eq!(form.call(), None);
        let errors = form.errors.get_untracked();
        assert_eq!(errors["expires_at"], t("promotion.end_invalid"));
        assert!(errors.contains_key("usage_limit"));

        form.ends.set("2027-02-01T00:00".into());
        form.limit.set("10".into());
        fake.reply("POST /promotions", 201, promotion());
        assert!(block_on(form.submit(&api)).is_some());
        assert_eq!(
            fake.bodies("POST /promotions"),
            [
                json!({ "name": "Spring", "description": null, "kind": "coupon_code", "code": "SPRING",
                "starts_at": "2027-01-01T09:30:00Z", "expires_at": "2027-02-01T00:00:00Z",
                "usage_limit": 10,
                "rules": [{ "kind": "item_total", "config": { "amount_min": "20", "operator_min": "gte" } }],
                "actions": [{ "kind": "order_discount",
                    "calculator": { "kind": "flat_percent_item_total", "config": { "percent": "12.5" } } }] })
            ]
        );

        let auto = PromotionForm::new(None, context());
        auto.name.set("Sale".into());
        auto.code.set("ignored".into());
        auto.kind.set("automatic");
        auto.discount.set("flat_rate");
        auto.value.set("0.00".into());
        assert_eq!(auto.call(), None);
        auto.value.set("5".into());
        let body = auto.call().unwrap().body.unwrap();
        assert_eq!(body["kind"], "automatic");
        assert_eq!(body["code"], Value::Null);
        assert_eq!(body["starts_at"], Value::Null);
        assert_eq!(body["rules"], json!([]));
        assert_eq!(
            body["actions"][0]["calculator"],
            json!({ "kind": "flat_rate", "config": { "amount": { "amount": "5", "currency": "USD" } } })
        );
    });
}

#[test]
fn edits_keep_stored_times_and_other_rules_and_actions() {
    run(|fake, api| {
        let mut value = promotion();
        value["rules"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "id": "r2", "kind": "product", "config": { "match_policy": "any" }, "product_ids": ["x"] }));
        value["actions"].as_array_mut().unwrap().push(
            json!({ "id": "a2", "kind": "free_shipping", "position": 1, "calculator": null }),
        );
        let form = PromotionForm::new(Some(&parse(value)), context());
        assert_eq!(form.value.get_untracked(), "5.00");
        assert_eq!(form.minimum.get_untracked(), "20.00");
        assert_eq!(form.starts.get_untracked(), "2026-12-29T05:56");
        form.minimum.set(String::new());
        fake.reply(
            "PATCH /promotions/p1",
            422,
            json!({ "error": { "code": "code_taken", "message": "taken", "fields": { "code": ["is already used"] } } }),
        );
        assert_eq!(block_on(form.submit(&api)), None);
        assert_eq!(
            form.errors.get_untracked()["code"],
            "That code is already in use. Enter another code."
        );
        let sent = &fake.bodies("PATCH /promotions/p1")[0];
        assert_eq!(sent["starts_at"], "2026-12-29T05:56:10.123Z");
        assert_eq!(
            sent["rules"],
            json!([{ "kind": "product", "config": { "match_policy": "any" }, "product_ids": ["x"] }])
        );
        assert_eq!(sent["actions"][1]["kind"], "free_shipping");
    });
}

#[test]
fn promotions_list_and_follow_permissions() {
    run(|fake, api| {
        let reader = Permissions::new(["read_promotions".to_owned()]);
        let writer = Permissions::new(["write_promotions".to_owned()]);
        let mut used = parse(promotion());
        assert!(Promotion::can_edit(&writer) && !Promotion::can_edit(&reader));
        assert!(!used.can_delete(&writer));
        assert_eq!(used.usage(), "2 / 10");
        let details = promotion_details(&used, &context()).to_html();
        assert!(details.contains("USD 5.00") && details.contains("USD 20.00"));
        used.can_be_deleted = true;
        used.usage_limit = None;
        assert!(used.can_delete(&writer) && !used.can_delete(&reader));
        assert_eq!(used.usage(), "2");
        let html = promotion_rows(vec![used], &|p| format!("/admin/s1/{p}"), "UTC").to_html();
        assert!(html.contains(r#"href="/admin/s1/promotions/p1""#));
        assert!(html.contains("Coupon code") && html.contains("spring"));
        assert_eq!(
            promotions_path("a b", None),
            "/promotions?limit=25&filter[search][contains]=a%20b"
        );
        fake.reply(
            "DELETE /promotions/p1",
            422,
            json!({ "error": { "code": "promotion_already_used", "message": "used" } }),
        );
        let err = block_on(api.request::<Value>("DELETE", "/promotions/p1", None)).unwrap_err();
        assert_eq!(
            promotion_error(&err, "x", &[]),
            "This promotion has been used on an order. Give it an end date to stop it."
        );
    });
}

#[test]
fn percentages_and_times_are_checked() {
    for good in ["0.5", "10", "100", "100.0", "99.9999"] {
        assert!(is_percent(good), "{good}");
    }
    for bad in ["", "0", "100.01", "101", "-5", "1.23456", "abc"] {
        assert!(!is_percent(bad), "{bad}");
    }
    assert_eq!(
        to_local("2028-02-29T23:59:59.000Z", "UTC"),
        "2028-02-29T23:59"
    );
    assert_eq!(
        to_utc("2028-02-29T23:59", "UTC").as_deref(),
        Some("2028-02-29T23:59:00Z")
    );
    for bad in ["", "2027-02-29T10:00", "2027-01-01", "2027-01-01T24:00"] {
        assert_eq!(to_utc(bad, "UTC"), None, "{bad}");
    }
}
