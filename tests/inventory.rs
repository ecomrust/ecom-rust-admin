mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{ClientError, Permissions, StoreClient};
use ecom_rust_admin::api::Page;
use ecom_rust_admin::inventory::{
    AddLevelForm, ChangeForm, Level, Movement, Reservation, VariantPick, level_rows, levels_path,
    locations, movement_rows, preview, reservation_rows, stock_error, variants, whole,
};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::ui::Load;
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

fn level(id: &str, variant: &str) -> Value {
    json!({ "id": id, "stock_location_id": "l1", "stock_location_name": "Main", "variant_id": variant,
        "product_id": "p1", "variant_name": "Mug", "variant_sku": null, "options_text": "Size: S",
        "count_on_hand": 10, "allocated_count": 2, "reserved_count": 1, "available_count": 8,
        "incoming_count": 0 })
}

fn pick() -> VariantPick {
    VariantPick {
        id: "v1".into(),
        product_name: "Mug".into(),
        sku: None,
        options_text: String::new(),
    }
}

fn page(data: Value, next: Option<&str>) -> Value {
    json!({ "data": data, "meta": { "next_cursor": next, "has_more": next.is_some() } })
}

fn refusal(code: &str) -> Value {
    json!({ "error": { "code": code, "message": "refused" } })
}

#[test]
fn loads_show_their_own_copy_and_keep_the_shared_one() {
    Owner::new().with(|| {
        let load = Load::<u8>::idle();
        let own = || {
            load.view_as(Some(2), t("stock.loading"), t("stock.error"), |n| n)
                .to_html()
        };
        let shared = || load.view(Some(2), |n| n).to_html();
        let html = own();
        assert!(html.contains(r#"aria-label="Loading stock levels""#));
        assert!(html.contains(">Loading stock levels<"));
        assert!(!shared().contains("Loading stock levels"));

        load.state
            .set(Some(Err(ClientError::Network("down".into()))));
        assert!(own().contains(
            "Could not load stock levels. Retry, or sign in again if your session expired."
        ));
        assert!(shared().contains("Could not load this page."));

        let missing = ClientError::Api {
            status: 404,
            code: "not_found".into(),
            message: String::new(),
            fields: Default::default(),
            details: Value::Null,
        };
        load.state.set(Some(Err(missing)));
        let html = load
            .record_as(t("stock.detail_loading"), t("stock.detail_error"), |n| n)
            .to_html();
        assert!(html.contains("This page does not exist."));
    });
}

#[test]
fn stock_lists_page_and_filter() {
    run(|fake, api| {
        assert_eq!(levels_path("", "", None), "/stock_levels?limit=25");
        let path = "/stock_levels?limit=25&filter[search][contains]=mug&filter[stock_location_id][eq]=l1&cursor=c1";
        assert_eq!(levels_path(" mug ", "l1", Some("c1")), path);
        fake.reply(
            &format!("GET {path}"),
            200,
            page(json!([level("s1", "v1")]), Some("c2")),
        );
        let rows: Page<Level> = block_on(api.get(path)).unwrap();
        assert_eq!(rows.meta.next_cursor.as_deref(), Some("c2"));
        let html = level_rows(rows.data, &|p| format!("/admin/s1/{p}")).to_html();
        assert!(html.contains(r#"href="/admin/s1/inventory?level=s1""#));
        for column in [
            "Product",
            "Location",
            "On hand",
            "Allocated",
            "Reserved",
            "Available",
            "Incoming",
            "Size: S",
            "None",
        ] {
            assert!(html.contains(column), "{column}");
        }

        let place = |id: &str| json!({ "id": id, "name": id, "active": true, "is_default": false });
        fake.reply(
            "GET /stock_locations?limit=100",
            200,
            page(json!([place("a")]), Some("a")),
        );
        fake.reply(
            "GET /stock_locations?limit=100&cursor=a",
            200,
            page(json!([place("b")]), None),
        );
        assert_eq!(block_on(locations(&api)).unwrap().len(), 2);
    });
}

#[test]
fn variant_search_needs_read_products_and_two_characters() {
    run(|fake, api| {
        assert!(
            block_on(variants(&api, &perms(&["read_stock"]), "mug", None))
                .unwrap()
                .data
                .is_empty()
        );
        assert!(
            block_on(variants(&api, &perms(&["read_products"]), " m ", None))
                .unwrap()
                .data
                .is_empty()
        );
        assert!(fake.keys().is_empty());
        fake.reply(
            "GET /variants?limit=25&filter[search][contains]=mu",
            200,
            page(json!([{ "id": "v1", "product_id": "p1", "sku": "MUG", "product_name": "Mug", "options_text": "Size: S" }]), Some("v1")),
        );
        let reader = perms(&["read_products"]);
        let found = block_on(variants(&api, &reader, "mu", None)).unwrap();
        assert_eq!(found.data[0].label(), "Mug (Size: S)");
        fake.reply(
            "GET /variants?limit=25&filter[search][contains]=mu&cursor=v1",
            200,
            page(json!([{ "id": "v2", "product_id": "p1", "sku": null, "product_name": "Mug", "options_text": "Size: M" }]), None),
        );
        let next = block_on(variants(
            &api,
            &reader,
            "mu",
            found.meta.next_cursor.as_deref(),
        ))
        .unwrap();
        assert_eq!(next.data[0].id, "v2");
        assert_eq!(next.meta.next_cursor, None);
    });
}

#[test]
fn adding_a_level_refuses_an_existing_pair() {
    run(|fake, api| {
        let form = AddLevelForm::default();
        assert!(!block_on(form.submit(&api)));
        assert_eq!(form.errors.get_untracked().len(), 3);
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("stock.add_error"))
        );

        form.variant.set(Some(pick()));
        form.location.set("l1".into());
        form.count.set("4".into());
        let first = format!("GET {}", levels_path("Mug", "l1", None));
        let second = format!("GET {}", levels_path("Mug", "l1", Some("x")));
        fake.reply(&first, 200, page(json!([level("x", "v2")]), Some("x")));
        fake.reply(&second, 200, page(json!([level("y", "v1")]), None));
        assert!(!block_on(form.submit(&api)));
        assert_eq!(form.existing.get_untracked().as_deref(), Some("y"));
        assert_eq!(
            form.errors.get_untracked()["variant_id"],
            "This variant already has stock at that location. Open it to adjust stock."
        );

        fake.reply(&first, 200, page(json!([]), None));
        fake.reply(
            "POST /stock_levels/bulk_upsert",
            200,
            json!({ "stock_level_count": 1 }),
        );
        assert!(block_on(form.submit(&api)));
        assert_eq!(
            fake.bodies("POST /stock_levels/bulk_upsert")[0],
            json!({ "stock_levels": [{ "variant_id": "v1", "stock_location_id": "l1", "count_on_hand": 4 }] })
        );
    });
}

#[test]
fn stock_changes_adjust_or_recount() {
    assert_eq!(whole("-3"), Some(-3));
    assert_eq!(whole("1.5"), None);
    assert_eq!(whole(""), None);
    assert_eq!(whole("99999999999"), None);
    assert_eq!(preview("adjust", "-3", 10), Some(7));
    assert_eq!(preview("adjust", "0", 10), None);
    assert_eq!(preview("recount", "6", 10), Some(6));
    assert_eq!(preview("recount", "-1", 10), None);

    run(|fake, api| {
        let form = ChangeForm::default();
        form.amount.set("0".into());
        assert!(form.call("s1").is_none());
        assert!(form.errors.get_untracked().contains_key("reason"));

        form.amount.set("-30".into());
        form.reason.set(" damaged ".into());
        fake.reply("PATCH /stock_levels/s1", 422, refusal("negative_stock"));
        assert!(block_on(form.submit(&api, "s1")).is_none());
        assert_eq!(
            fake.bodies("PATCH /stock_levels/s1")[0],
            json!({ "adjustment": -30, "reason": "damaged" })
        );
        assert_eq!(
            form.errors.get_untracked()["adjustment"],
            "On-hand stock cannot go below zero. Enter a smaller reduction."
        );

        form.mode.set("recount".into());
        form.amount.set("7".into());
        fake.reply("PATCH /stock_levels/s1", 200, level("s1", "v1"));
        assert!(block_on(form.submit(&api, "s1")).is_some());
        assert_eq!(
            fake.bodies("PATCH /stock_levels/s1")[1],
            json!({ "count_on_hand": 7, "reason": "recount" })
        );
    });
}

#[test]
fn movements_and_reservations_render() {
    let movement = |kind: &str, quantity: i32| -> Movement {
        serde_json::from_value(json!({ "kind": kind, "quantity": quantity, "reason": null,
            "order_id": "o1", "order_number": "R1", "stock_transfer_id": null,
            "created_at": "2026-12-29T05:56:10.000Z" }))
        .unwrap()
    };
    assert_eq!(
        movement("reserved", 2).signed(),
        movement("allocated", 2).signed()
    );
    assert_eq!(
        movement("unreserved", 2).signed(),
        movement("released", 2).signed()
    );
    assert_eq!(movement("reserved", 2).signed(), "+2");
    assert_eq!(movement("unreserved", 2).signed(), "−2");
    assert_eq!(movement("shipped", 3).signed(), "−3");
    assert_eq!(movement("adjusted", -4).signed(), "−4");
    assert_eq!(movement("reserved", 1).label(), "Reserved");
    assert_eq!(movement("unreserved", 1).label(), "Unreserved");

    Owner::new().with(|| {
        let mut moved = movement("shipped", 1);
        moved.order_id = None;
        moved.stock_transfer_id = Some("t1".into());
        let html =
            movement_rows(vec![movement("allocated", 2), moved], "s1", "UTC", true).to_html();
        assert!(html.contains(r#"href="/admin/s1/orders/o1""#));
        assert!(html.contains(r#"href="/admin/s1/transfers/t1""#));
        let hidden = movement_rows(vec![movement("allocated", 2)], "s1", "UTC", false).to_html();
        assert!(!hidden.contains("/orders/o1"));

        let held = |cart: Option<&str>, order: Option<&str>| -> Reservation {
            serde_json::from_value(json!({ "quantity": 2, "cart_id": cart, "order_id": order,
                "expires_at": "2026-12-29T06:00:00.000Z", "active": true }))
            .unwrap()
        };
        let html = reservation_rows(vec![held(Some("c1"), None)], "s1", "UTC", true).to_html();
        assert!(html.contains("Cart") && html.contains("2026-12-29T06:00:00.000Z"));
        let html = reservation_rows(vec![held(None, Some("o1"))], "s1", "UTC", true).to_html();
        assert!(html.contains("/admin/s1/orders/o1") && !html.contains("2026-12-29"));
    });
}

#[test]
fn restarting_a_paged_list_returns_to_its_first_page() {
    Owner::new().with(|| {
        let load = Load::<u8>::idle();
        let cursor = RwSignal::new(Some("c2".to_owned()));
        load.restart(cursor);
        assert_eq!(cursor.get_untracked(), None);
        load.restart(cursor);
        assert_eq!(cursor.get_untracked(), None);
    });
}

#[test]
fn stock_errors_use_the_contract_copy() {
    let api = |code: &str, status| ClientError::Api {
        status,
        code: code.into(),
        message: "x".into(),
        fields: Default::default(),
        details: Value::Null,
    };
    assert_eq!(
        stock_error(&api("same_location", 422), "b", &[]),
        "Choose two different locations."
    );
    assert_eq!(
        stock_error(&api("items_required", 422), "b", &[]),
        "Add at least one item to this transfer first."
    );
    for (code, key) in [
        ("incoming_stock", "error.incoming_stock"),
        ("quantity_overflow", "error.quantity_overflow"),
        ("location_deleted", "error.location_deleted"),
    ] {
        assert_eq!(stock_error(&api(code, 422), "b", &[]), t(key));
    }
    assert_eq!(stock_error(&api("conflict", 409), "b", &[]), "b (x)");
    assert_eq!(
        stock_error(&api("internal_error", 500), "banner", &[]),
        "banner"
    );
}
