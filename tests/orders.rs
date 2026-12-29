mod common;

use common::signed_in;
use ecom_dashboard_core::{Permissions, navigation};
use ecom_rust_admin::api::{Context, products};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::orders::{
    Order, Payment, cancel, order_rows, orders, payment_list, payment_notice, payments,
};
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

fn order(id: &str, status: &str, payment: &str) -> Value {
    let draft = status == "draft";
    json!({
        "id": id, "number": format!("R-{id}"), "status": status, "payment_status": payment,
        "fulfillment_status": "unfulfilled", "cart_id": "c1", "email": "shopper@example.com",
        "currency": "USD", "item_total": "50.00", "delivery_total": "0", "discount_total": "0.00",
        "additional_tax_total": "2.50", "total": "52.50", "total_quantity": 2,
        "completed_at": if draft { Value::Null } else { json!("2026-12-29T05:56:10.000Z") },
        "canceled_at": null, "created_at": "2026-12-29T05:56:00.000Z",
        "items": [{ "id": "l1", "variant_id": "v1", "product_id": "p1", "quantity": 2, "price": "25.00",
            "amount": "50.00", "name": "Shirt", "sku": null, "options_text": "" }]
    })
}

fn payment(status: &str, unknown: bool) -> Value {
    json!({ "id": "pay1", "payment_method_id": "m1", "status": status, "amount": "52.50",
        "currency": "USD", "outcome_unknown": unknown, "payment_method": { "id": "m1", "name": "Pay later" } })
}

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

fn parse(value: Value) -> Order {
    serde_json::from_value(value).unwrap()
}

#[test]
fn switching_store_requests_that_stores_lists() {
    let (fake, client) = signed_in();
    for (store, id) in [("s1", "one"), ("s2", "two")] {
        fake.reply(
            &format!("GET /orders @{store}"),
            200,
            json!({ "data": [order(id, "placed", "authorized")] }),
        );
        fake.reply(
            &format!("GET /products @{store}"),
            200,
            json!({ "data": [] }),
        );
    }
    let first = block_on(orders(&client.store("s1"))).unwrap();
    let second = block_on(orders(&client.store("s2"))).unwrap();
    assert_eq!(first[0].id, "one");
    assert_eq!(second[0].id, "two");
    block_on(products(&client.store("s2"), "")).unwrap();
    let stores: Vec<_> = fake
        .calls
        .borrow()
        .iter()
        .map(|call| call.header("X-Ecom-Store-Id").unwrap().to_owned())
        .collect();
    assert_eq!(stores, ["s1", "s2", "s2"]);
}

#[test]
fn order_list_shows_drafts_in_flight() {
    Owner::new().with(|| {
        let context = Context {
            default_currency: "USD".into(),
            timezone: "UTC".into(),
        };
        let rows = vec![
            parse(order("a", "placed", "authorized")),
            parse(order("b", "draft", "processing")),
        ];
        let html = order_rows(rows, &|p| format!("/admin/s1/{p}"), &context).to_html();
        assert!(html.contains(r#"href="/admin/s1/orders/b""#));
        assert!(html.contains("In progress"));
        assert!(html.contains("processing"));
        assert!(html.contains("USD 52.50"));
    });
    assert_eq!(t("orders.empty"), "No orders yet");
}

#[test]
fn only_placed_unfulfilled_orders_can_be_canceled() {
    let writer = perms(&["read_orders", "write_orders"]);
    let placed = parse(order("a", "placed", "authorized"));
    assert!(placed.can_cancel(&writer));
    assert!(!placed.can_cancel(&perms(&["read_orders"])));
    assert!(!parse(order("b", "draft", "processing")).can_cancel(&writer));
    assert!(!parse(order("c", "canceled", "voided")).can_cancel(&writer));
    let mut shipped = placed.clone();
    shipped.fulfillment_status = Some("fulfilled".into());
    assert!(!shipped.can_cancel(&writer));

    assert_eq!(
        placed.totals(),
        vec![("Subtotal", "50.00".to_owned()), ("Tax", "2.50".to_owned())]
    );

    let (fake, client) = signed_in();
    fake.reply(
        "POST /orders/a/cancel",
        200,
        order("a", "canceled", "voided"),
    );
    let canceled = block_on(cancel(&client.store("s1"), "a")).unwrap();
    assert_eq!(canceled.status, "canceled");
    assert!(fake.calls.borrow()[0].header("Idempotency-Key").is_some());
}

#[test]
fn payments_need_read_payments() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    assert_eq!(
        block_on(payments(&api, &perms(&["read_orders"]), "a")),
        Ok(None)
    );
    assert!(fake.keys().is_empty());

    fake.reply(
        "GET /orders/a/payments",
        200,
        json!({ "data": [payment("pending", false)], "meta": { "has_more": false } }),
    );
    let list = block_on(payments(&api, &perms(&["read_payments"]), "a"))
        .unwrap()
        .unwrap();
    assert_eq!(list[0].method(), "Pay later");
    let html = Owner::new().with(|| payment_list(list, "authorized", None).to_html());
    assert!(html.contains("Pay later") && html.contains("USD 52.50"));
}

#[test]
fn unsettled_payments_have_distinct_copy() {
    let render = |value: Value| {
        let list: Vec<Payment> = vec![serde_json::from_value(value).unwrap()];
        Owner::new().with(|| payment_list(list, "processing", None).to_html())
    };
    let processing = render(payment("processing", false));
    assert!(processing.contains("Payment is still being confirmed."));
    let unknown = render(payment("processing", true));
    assert!(unknown.contains("outcome_unknown"));
    assert!(unknown.contains("Payment outcome is unknown. Do not retry."));
    assert!(!unknown.contains("still being confirmed"));
    assert_eq!(payment_notice("pending"), None);
}

#[test]
fn navigation_follows_permission_keys() {
    let keys = |p: &[&str]| {
        navigation(&perms(p))
            .into_iter()
            .map(|n| n.key)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys(&["read_orders"]), ["orders"]);
    assert_eq!(keys(&["read_products"]), ["products"]);
    assert!(keys(&[]).is_empty());
    let stock = navigation(&perms(&["read_stock"]));
    assert_eq!(stock[0].key, "inventory");
    assert_eq!(stock[0].children[0].path, "transfers");
}
