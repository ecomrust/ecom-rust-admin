mod common;

use common::signed_in;
use ecom_dashboard_core::{Permissions, navigation};
use ecom_rust_admin::api::{Context, Retries, products};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::orders::{
    AmountForm, CreateReturn, FulfillForm, Fulfillment, FulfillmentPanel, Order, OrderReturn,
    Payment, PaymentAction, ReceiveReturn, RefundReturn, TrackingForm, amount_like, cancel,
    cancel_refusal, fulfillment_error, fulfillment_summary, fulfillments, open_panel, order_rows,
    orders, payment_error, payment_list, payment_notice, payments, refund_rows, refunds,
    return_error, returnable, stale,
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

    let rows: Vec<_> = placed
        .totals()
        .rows
        .into_iter()
        .map(|r| (r.label, r.amount))
        .collect();
    assert_eq!(
        rows,
        [
            ("Subtotal".to_owned(), "50.00".to_owned()),
            ("Tax".to_owned(), "2.50".to_owned())
        ]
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
    assert_eq!(
        keys(&[
            "read_products",
            "read_categories",
            "read_orders",
            "read_stock",
            "read_customers",
            "read_gift_cards",
            "read_store_credits",
            "read_promotions",
            "read_settings",
        ]),
        [
            "products",
            "orders",
            "inventory",
            "customers",
            "companies",
            "loyalty",
            "promotions",
            "settings",
        ]
    );
    assert_eq!(keys(&["read_settings"]).last().copied(), Some("settings"));
}

fn fulfillment(status: &str, kind: &str) -> Value {
    json!({ "id": "f1", "number": "R-a-F1", "order_id": "a", "status": status,
        "fulfillment_type": kind, "stock_location_id": "l", "stock_location_name": "Main",
        "currency": "USD", "cost": "0", "total": "0", "delivery_method_name": "Standard",
        "tracking_number": null, "carrier": null,
        "items": [
            { "id": "i1", "line_item_id": "l1", "variant_id": "v1", "name": "Shirt", "quantity": 2, "status": "on_hand" },
            { "id": "i2", "line_item_id": "l1", "variant_id": "v1", "name": "Shirt", "quantity": 1, "status": "backordered" },
            { "id": "i3", "line_item_id": "l2", "variant_id": "v2", "name": "Mug", "quantity": 1, "status": "on_hand" }
        ],
        "deliveries": [], "fulfilled_at": null, "delivered_at": null, "canceled_at": null })
}

fn shipment(value: Value) -> Fulfillment {
    serde_json::from_value(value).unwrap()
}

#[test]
fn fulfilling_sends_bounded_quantities_and_tracking() {
    Owner::new().with(|| {
        let mut lines = parse(order("a", "placed", "paid")).items;
        lines[0].options_text = "Size: S".into();
        let f = shipment(fulfillment("unfulfilled", "shipping"));
        let units = f.units(&lines);
        assert_eq!(units.len(), 2);
        assert_eq!(units[0].name, "Shirt (Size: S)");
        assert_eq!((units[0].quantity, units[0].backordered), (3, true));

        let form = FulfillForm::new(&f, &lines);
        let rows = form.lines.get_value();
        assert_eq!(rows[0].1.get_untracked(), "3");
        rows[0].1.set("4".into());
        form.tracking.carrier.set("UPS".into());
        assert_eq!(form.call("a", "f1"), None);
        let errors = form.errors.get_untracked();
        assert_eq!(errors["l1"], "Enter a whole number from 0 to 3.");
        assert_eq!(errors["tracking_number"], "Enter a tracking number.");

        rows[0].1.set("0".into());
        rows[1].1.set("0".into());
        form.tracking.number.set(" 1z9 ".into());
        assert_eq!(form.call("a", "f1"), None);
        assert_eq!(form.error.get_untracked().as_deref(), Some(t("fulfillment.nothing")));

        rows[0].1.set("1".into());
        let call = form.call("a", "f1").unwrap();
        assert_eq!(call.path, "/orders/a/fulfillments/f1/fulfill");
        assert_eq!(
            call.body.unwrap(),
            json!({ "items": [{ "line_item_id": "l1", "quantity": 1 }, { "line_item_id": "l2", "quantity": 0 }],
                "tracking_number": "1z9", "carrier": "UPS", "notify_customer": true })
        );

        let pickup = FulfillForm::new(&shipment(fulfillment("unfulfilled", "pickup")), &[]);
        pickup.tracking.carrier.set("UPS".into());
        assert_eq!(pickup.call("a", "f1").unwrap().body.unwrap()["carrier"], Value::Null);

        let edit = TrackingForm::new(&shipment(fulfillment("fulfilled", "shipping")));
        assert_eq!(edit.call("a", "f1"), None);
        edit.tracking.number.set("ABC".into());
        let call = edit.call("a", "f1").unwrap();
        assert_eq!(call.method, "PATCH");
        assert_eq!(call.body.unwrap(), json!({ "tracking_number": "ABC", "carrier": null }));
    });
}

#[test]
fn fulfillments_need_read_fulfillments_and_render() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    assert_eq!(
        block_on(fulfillments(&api, &perms(&["read_orders"]), "a")),
        Ok(None)
    );
    assert!(fake.keys().is_empty());
    let mut sent = fulfillment("fulfilled", "shipping");
    sent["tracking_number"] = json!("1Z9");
    sent["carrier"] = json!("UPS");
    fake.reply(
        "GET /orders/a/fulfillments",
        200,
        json!({ "data": [sent], "meta": { "has_more": false } }),
    );
    let list = block_on(fulfillments(&api, &perms(&["read_fulfillments"]), "a"))
        .unwrap()
        .unwrap();
    assert!(list[0].shipped() && !list[0].open());
    let html = Owner::new()
        .with(|| fulfillment_summary(&list[0], &[], "UTC", Signal::from(true)).to_html());
    for text in [
        "R-a-F1",
        "Shipping",
        "Main",
        "Standard",
        "UPS",
        "1Z9",
        "fulfilled",
        "Backordered",
    ] {
        assert!(html.contains(text), "{text}");
    }
    assert_eq!(
        shipment(fulfillment("unfulfilled", "pickup")).action(),
        "Mark ready for pickup"
    );
    assert_eq!(
        shipment(fulfillment("unfulfilled", "digital")).action(),
        "Deliver downloads"
    );
}

#[test]
fn fulfillment_refusals_use_their_copy() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    let refusal = |status: u16, code: &str| {
        fake.reply(
            "POST /orders/a/cancel",
            status,
            json!({ "error": { "code": code, "message": "no" } }),
        );
        block_on(cancel(&api, "a")).unwrap_err()
    };
    for (code, key) in [
        ("order_not_paid", "error.order_not_paid"),
        ("backordered_units", "error.backordered_units"),
        ("insufficient_stock", "error.fulfillment_stock"),
        ("dispatch_in_progress", "error.dispatch_in_progress"),
    ] {
        let err = refusal(422, code);
        assert_eq!(fulfillment_error(&err, "banner", &[]), t(key));
        assert!(!stale(&err));
    }
    let err = refusal(422, "cannot_fulfill");
    assert!(stale(&err));
    assert_eq!(
        fulfillment_error(&refusal(500, "internal_error"), "banner", &[]),
        "banner"
    );

    let writer = perms(&["write_orders"]);
    let mut placed = parse(order("a", "placed", "paid"));
    for (status, allowed) in [
        ("backorder", true),
        ("partial", false),
        ("delivered", false),
    ] {
        placed.fulfillment_status = Some(status.into());
        assert_eq!(placed.can_cancel(&writer), allowed, "{status}");
    }
    let err = refusal(422, "not_cancellable");
    assert_eq!(
        cancel_refusal(Some(&placed), &err),
        t("order.cancel_shipped")
    );
    let canceled = parse(order("a", "canceled", "voided"));
    assert_eq!(
        cancel_refusal(Some(&canceled), &err),
        t("order.cancel_closed")
    );
}

#[test]
fn reopening_an_open_fulfillment_form_keeps_it() {
    Owner::new().with(|| {
        let panel = RwSignal::new(None);
        let fulfill = || FulfillmentPanel::Fulfill("f1".into());
        assert!(open_panel(panel, fulfill()));
        assert!(!open_panel(panel, fulfill()));
        assert!(panel.get_untracked() == Some(fulfill()));
        assert!(open_panel(panel, FulfillmentPanel::Track("f1".into())));
        assert!(open_panel(panel, fulfill()));
    });
}

fn flagged(status: &str, capture: bool, void: bool) -> Payment {
    let mut value = payment(status, false);
    value["can_capture"] = json!(capture);
    value["can_void"] = json!(void);
    serde_json::from_value(value).unwrap()
}

#[test]
fn payment_actions_follow_kernel_flags_and_permissions() {
    use PaymentAction::{Capture, Void};
    let writer = perms(&["read_payments", "write_payments"]);
    assert_eq!(
        flagged("pending", true, true).actions(&writer),
        [Capture, Void]
    );
    assert_eq!(flagged("completed", false, true).actions(&writer), [Void]);
    assert!(
        flagged("processing", false, false)
            .actions(&writer)
            .is_empty()
    );
    // An abandoned claim still reads processing while the kernel allows a new one.
    assert_eq!(
        flagged("processing", true, false).actions(&writer),
        [Capture]
    );
    assert!(
        flagged("pending", true, true)
            .actions(&perms(&["read_payments"]))
            .is_empty()
    );
    let mut unknown = flagged("processing", true, true);
    unknown.outcome_unknown = true;
    assert!(unknown.actions(&writer).is_empty());

    let call = Void.call("a", "pay1", "");
    assert_eq!(
        (call.path.as_str(), call.body),
        ("/orders/a/payments/pay1/void", None)
    );
    assert_eq!(
        Capture.outcome("completed", false),
        ("Payment captured.", false)
    );
    assert_eq!(
        Capture.outcome("processing", false),
        (t("payment.requested"), false)
    );
    assert_eq!(Void.outcome("void", false), ("Payment voided.", false));
    assert!(Void.outcome("pending", false).1);
}

#[test]
fn capture_defaults_to_the_full_amount() {
    Owner::new().with(|| {
        let pay = flagged("pending", true, true);
        let form = AmountForm::new();
        form.reset(PaymentAction::Capture, &pay);
        assert_eq!(form.amount.get_untracked(), "52.50");
        form.amount.set(" 052.5 ".into());
        let amount = form.check(PaymentAction::Capture, &pay).unwrap();
        assert_eq!(amount, "52.50");
        let call = PaymentAction::Capture.call("a", "pay1", &amount);
        assert_eq!(call.path, "/orders/a/payments/pay1/capture");
        assert_eq!(call.body.unwrap(), json!({ "amount": "52.50" }));
        assert_eq!(
            PaymentAction::Capture.confirmation(&pay, &amount),
            "USD 52.50 will be collected through Pay later."
        );
        for (typed, key) in [
            ("10", "payment.capture_full"),
            ("0.00", "payment.amount_invalid"),
            ("-1", "payment.amount_invalid"),
            ("52.501", "payment.amount_invalid"),
        ] {
            form.amount.set(typed.into());
            assert_eq!(form.check(PaymentAction::Capture, &pay), None);
            assert_eq!(form.errors.get_untracked()["amount"], t(key));
        }
    });
    assert_eq!(amount_like("1200", "900").as_deref(), Some("1200"));
    assert_eq!(amount_like("1.5", "900"), None);
    assert_eq!(amount_like("0.5", "9.000").as_deref(), Some("0.500"));

    let (fake, client) = signed_in();
    fake.reply(
        "POST /orders/a/cancel",
        409,
        json!({ "error": { "code": "provider_outcome_unknown", "message": "no" } }),
    );
    let err = block_on(cancel(&client.store("s1"), "a")).unwrap_err();
    assert_eq!(payment_error(&err, "banner", &[]), t("payment.unknown"));
}

#[test]
fn refunds_stay_within_the_refundable_balance() {
    use PaymentAction::Refund;
    let mut pay = flagged("completed", false, false);
    pay.refundable_amount = "20.00".into();
    let refunder = perms(&["read_payments", "write_refunds"]);
    assert_eq!(pay.actions(&refunder), [Refund]);
    assert!(
        pay.actions(&perms(&["write_payments", "read_refunds"]))
            .is_empty()
    );
    let mut spent = pay.clone();
    spent.refundable_amount = "0.00".into();
    assert!(spent.actions(&refunder).is_empty());

    Owner::new().with(|| {
        let form = AmountForm::new();
        form.reset(Refund, &pay);
        assert_eq!(form.amount.get_untracked(), "");
        for (typed, key) in [
            ("", "payment.amount_invalid"),
            ("0", "payment.amount_invalid"),
            ("20.01", "refund.exceeds"),
            ("100", "refund.exceeds"),
        ] {
            form.amount.set(typed.into());
            assert_eq!(form.check(Refund, &pay), None);
            assert_eq!(form.errors.get_untracked()["amount"], t(key));
        }
        form.amount.set("9.5".into());
        assert_eq!(form.check(Refund, &pay).as_deref(), Some("9.50"));
        form.amount.set("20".into());
        let amount = form.check(Refund, &pay).unwrap();
        let call = Refund.call("a", "pay1", &amount);
        assert_eq!(call.path, "/orders/a/refunds");
        assert_eq!(
            call.body.unwrap(),
            json!({ "payment_id": "pay1", "amount": "20.00" })
        );
        assert_eq!(
            Refund.confirmation(&pay, &amount),
            "USD 20.00 will be refunded to Pay later. This cannot be undone."
        );
    });
    assert_eq!(
        Refund.outcome("completed", false),
        ("Refund issued.", false)
    );
    assert_eq!(
        Refund.outcome("requested", false),
        ("Refund in progress.", false)
    );
    assert_eq!(
        Refund.outcome("failed", false),
        (t("refund.issue_error"), true)
    );
}

#[test]
fn refunds_need_read_refunds_and_render() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    assert_eq!(
        block_on(refunds(&api, &perms(&["read_payments"]), "a")),
        Ok(None)
    );
    assert!(fake.keys().is_empty());
    fake.reply(
        "GET /orders/a/refunds",
        200,
        json!({ "data": [
            { "id": "r1", "payment_id": "pay1", "amount": "9.50", "currency": "USD", "status": "completed",
              "outcome_unknown": false, "created_at": "2026-12-29T05:56:10.000Z" },
            { "id": "r2", "payment_id": "pay1", "amount": "1.00", "currency": "USD", "status": "requested",
              "outcome_unknown": true, "created_at": "2026-12-29T06:56:10.000Z" }
        ], "meta": { "has_more": false } }),
    );
    let list = block_on(refunds(&api, &perms(&["read_refunds"]), "a"))
        .unwrap()
        .unwrap();
    let html = Owner::new().with(|| refund_rows(list, "UTC").to_html());
    for text in [
        "Amount",
        "Status",
        "Date",
        "USD 9.50",
        "completed",
        "outcome_unknown",
        "2026",
    ] {
        assert!(html.contains(text), "{text}");
    }
    fake.reply(
        "POST /orders/a/cancel",
        422,
        json!({ "error": { "code": "refund_amount_exceeds_balance", "message": "no" } }),
    );
    let err = block_on(cancel(&api, "a")).unwrap_err();
    assert_eq!(payment_error(&err, "banner", &[]), t("refund.exceeds"));
    fake.reply(
        "POST /orders/a/cancel",
        422,
        json!({ "error": { "code": "currency_mismatch", "message": "no" } }),
    );
    let err = block_on(cancel(&api, "a")).unwrap_err();
    assert_eq!(
        payment_error(&err, "banner", &[]),
        t("error.currency_mismatch")
    );
}

#[test]
fn unsettled_payment_writes_retry_with_the_same_key() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    let route = "POST /orders/a/refunds";
    Owner::new().with(|| {
        let retries = Retries::new();
        let refund = |amount: &str| PaymentAction::Refund.call("a", "pay1", amount);
        let send = |amount: &str| {
            let result =
                block_on(retries.send::<ecom_rust_admin::orders::Refund>(&api, refund(amount)));
            let key = fake
                .calls
                .borrow()
                .last()
                .unwrap()
                .header("Idempotency-Key")
                .unwrap()
                .to_owned();
            (result, key)
        };
        let done = json!({ "amount": "30.00", "currency": "USD", "status": "completed",
            "created_at": "2026-12-29T05:56:10.000Z" });
        let refuse = |status: u16, code: &str| {
            fake.reply(
                route,
                status,
                json!({ "error": { "code": code, "message": "no" } }),
            );
        };

        fake.drop_next(route);
        let (result, first) = send("30.00");
        assert_eq!(result.unwrap_err().code(), "network_error");
        assert!(retries.holds(&refund("30.00")));

        let mut pay = flagged("completed", false, false);
        pay.refundable_amount = "22.50".into();
        let form = AmountForm::new();
        form.amount.set("30".into());
        assert_eq!(form.check(PaymentAction::Refund, &pay), None);
        let retry = form.check_with(PaymentAction::Refund, &pay, |a| retries.holds(&refund(a)));
        assert_eq!(retry.as_deref(), Some("30.00"));

        refuse(500, "internal_error");
        let (_, other) = send("10.00");
        assert_ne!(other, first);
        fake.reply(route, 201, json!({}));
        let (result, again) = send("30.00");
        assert_eq!(result.unwrap_err().code(), "decode_error");
        assert_eq!(again, first);
        refuse(409, "idempotency_key_in_progress");
        assert_eq!(send("30.00").1, first);
        refuse(429, "rate_limit_exceeded");
        assert_eq!(send("30.00").1, first);
        fake.reply(route, 201, done.clone());
        let (result, last) = send("30.00");
        assert!(result.is_ok());
        assert_eq!(last, first);
        assert!(!retries.holds(&refund("30.00")));

        refuse(503, "provider_unavailable");
        assert_eq!(send("10.00").1, other);
        assert!(!retries.holds(&refund("10.00")));
        fake.reply(route, 201, done);
        assert_ne!(send("30.00").1, first);
    });
}

#[test]
fn failures_before_the_key_is_read_keep_a_held_key() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    let route = "POST /orders/a/refunds";
    let error = |code: &str| json!({ "error": { "code": code, "message": "no" } });
    Owner::new().with(|| {
        let retries = Retries::new();
        let call = PaymentAction::Refund.call("a", "pay1", "5.00");
        let send = || {
            let before = fake.calls.borrow().len();
            let result = block_on(retries.send::<Value>(&api, call.clone()));
            let key = fake.calls.borrow()[before]
                .header("Idempotency-Key")
                .unwrap()
                .to_owned();
            (result.unwrap_err().code().to_owned(), key)
        };
        fake.drop_next(route);
        let (_, key) = send();

        fake.reply(route, 401, error("invalid_token"));
        fake.reply("POST /auth/refresh", 409, error("refresh_in_progress"));
        fake.reply("POST /auth/refresh", 409, error("refresh_in_progress"));
        assert_eq!(send(), ("refresh_in_progress".to_owned(), key.clone()));
        assert!(retries.holds(&call));

        for (status, code) in [
            (400, "store_required"),
            (400, "invalid_idempotency_key"),
            (403, "access_denied"),
            (409, "refresh_in_progress"),
            (413, "request_too_large"),
            (422, "channel_mismatch"),
            (422, "channel_not_found"),
            (422, "validation_error"),
            (422, "idempotency_key_reused"),
            (404, "http_error"),
        ] {
            fake.reply(route, status, error(code));
            assert_eq!(send(), (code.to_owned(), key.clone()));
            assert!(retries.holds(&call), "{code}");
        }

        fake.reply(
            route,
            422,
            json!({ "error": { "code": "validation_error", "message": "no", "fields": { "amount": ["amount is invalid"] } } }),
        );
        assert_eq!(send().1, key);
        assert!(!retries.holds(&call));

        fake.drop_next(route);
        let (_, next) = send();
        assert_ne!(next, key);
        fake.reply(route, 401, error("invalid_token"));
        fake.reply("POST /auth/refresh", 401, error("invalid_refresh_token"));
        assert_eq!(send(), ("invalid_refresh_token".to_owned(), next));
        assert!(retries.holds(&call));
    });
}

#[test]
fn held_payment_writes_name_their_action() {
    for (action, amount) in [
        (PaymentAction::Capture, "52.50"),
        (PaymentAction::Void, ""),
        (PaymentAction::Refund, "10.00"),
    ] {
        let call = action.call("a", "pay1", amount);
        assert_eq!(
            PaymentAction::of(&call),
            Some((action, "pay1".to_owned(), amount.to_owned()))
        );
    }
    assert!(PaymentAction::Refund.allowed(&perms(&["write_refunds"])));
    assert!(!PaymentAction::Refund.allowed(&perms(&["write_payments"])));
    assert!(PaymentAction::Void.allowed(&perms(&["write_payments"])));
}

#[test]
fn refused_payment_writes_always_show_a_message() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    fake.reply(
        "POST /orders/a/cancel",
        422,
        json!({ "error": { "code": "refund_amount_exceeds_balance", "message": "no",
            "fields": { "amount": ["is more than the remaining balance"] } } }),
    );
    let err = block_on(cancel(&api, "a")).unwrap_err();
    Owner::new().with(|| {
        let form = AmountForm::new();
        let card = RwSignal::new(None);
        assert!(!form.refuse(PaymentAction::Refund, &err, false, card));
        assert_eq!(card.get_untracked().as_deref(), Some(t("refund.exceeds")));
        assert_eq!(form.error.get_untracked(), None);

        card.set(None);
        assert!(form.refuse(PaymentAction::Refund, &err, true, card));
        assert_eq!(form.errors.get_untracked()["amount"], t("refund.exceeds"));
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("refund.issue_error"))
        );
        assert_eq!(card.get_untracked(), None);
    });
}

#[test]
fn order_reloads_hold_the_page_and_never_overwrite_newer_data() {
    use ecom_dashboard_core::ClientError;
    use ecom_rust_admin::orders::{reread_order, resync, show_order};
    use ecom_rust_admin::ui::Load;
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        let api = client.store("s1");
        let context = Context {
            default_currency: "USD".into(),
            timezone: "UTC".into(),
        };
        let detail = Load::<(Context, Order)>::idle();
        let status = || {
            detail.state.with_untracked(|s| {
                s.as_ref()
                    .unwrap()
                    .as_ref()
                    .unwrap()
                    .1
                    .payment_status
                    .clone()
            })
        };
        block_on(
            detail.start(async { Ok((context.clone(), parse(order("o1", "placed", "paid")))) }),
        );

        let older =
            detail.start(async { Ok((context.clone(), parse(order("o1", "placed", "paid")))) });
        detail.state.set(Some(Ok((
            context.clone(),
            parse(order("o1", "placed", "paid")),
        ))));
        show_order(
            detail,
            Ok(parse(order("o1", "placed", "partially_refunded"))),
        );
        block_on(older);
        assert_eq!(status(), "partially_refunded");

        let busy = RwSignal::new(false);
        let list = Load::<&str>::idle();
        list.state.set(Some(Ok("old")));
        fake.drop_next("GET /orders/o1");
        fake.reply("GET /orders/o1", 200, order("o1", "placed", "refunded"));
        let held = fake.hold();
        let mut pending = Box::pin(resync(&api, "o1", busy, detail, async move {
            move || list.replace(Ok("new"))
        }));
        common::start(pending.as_mut());
        assert!(busy.get_untracked());
        assert_eq!(status(), "partially_refunded");
        assert_eq!(list.state.get_untracked(), Some(Ok("old")));
        held.set(false);
        block_on(pending);
        assert!(!busy.get_untracked());
        assert_eq!(status(), "refunded");
        assert_eq!(list.state.get_untracked(), Some(Ok("new")));

        fake.drop_next("GET /orders/o1");
        fake.drop_next("GET /orders/o1");
        let failed = block_on(reread_order(&api, "o1"));
        assert!(matches!(failed, Err(ClientError::Network(_))));
        show_order(detail, failed);
        assert!(detail.state.with_untracked(|s| matches!(s, Some(Err(_)))));
    });
}

#[test]
fn typed_totals_add_up_to_the_total() {
    let mut value = order("a", "placed", "pending");
    for (key, field) in [
        ("delivery_total", json!("5.00")),
        ("discount_total", json!("10.00")),
        ("fee_total", json!("1.50")),
        ("additional_tax_total", json!("4.00")),
        ("included_tax_total", json!("0.00")),
        ("total", json!("50.50")),
        ("amount_due", json!("1.50")),
        (
            "discounts",
            json!([{ "id": "d1", "label": "Spring", "amount": "10.00" }]),
        ),
        (
            "fees",
            json!([{ "id": "f1", "label": "Handling", "amount": "1.50" }]),
        ),
        (
            "tax_lines",
            json!([{ "id": "t1", "name": "Sales 10%", "rate": "0.1", "amount": "4.00", "included": false }]),
        ),
    ] {
        value[key] = field;
    }
    let totals = parse(value.clone()).totals();
    let labels: Vec<_> = totals.rows.iter().map(|r| r.label.as_str()).collect();
    assert_eq!(
        labels,
        ["Subtotal", "Spring", "Handling", "Delivery", "Sales 10%"]
    );
    let cents = |amount: &str| amount.replace('.', "").parse::<i64>().unwrap();
    let sum: i64 = totals
        .rows
        .iter()
        .map(|r| {
            if r.discount {
                -cents(&r.amount)
            } else {
                cents(&r.amount)
            }
        })
        .sum();
    assert_eq!(sum, cents(&totals.total));
    assert_eq!(totals.included_tax, None);
    let html = Owner::new().with(|| totals.view().to_html());
    assert!(html.contains("−USD 10.00"));
    assert!(html.contains("Amount due") && html.contains("USD 1.50"));
    assert!(!html.contains("Gift card applied") && !html.contains("Store credit applied"));

    value["gift_card_total"] = json!("8.00");
    value["store_credit_total"] = json!("2.00");
    let html = Owner::new().with(|| parse(value.clone()).totals().view().to_html());
    assert!(html.contains("Gift card applied") && html.contains("USD 8.00"));
    assert!(html.contains("Store credit applied") && html.contains("USD 2.00"));
    let gift_at = html.find("Gift card applied").unwrap();
    let credit_at = html.find("Store credit applied").unwrap();
    let due_at = html.find("Amount due").unwrap();
    assert!(gift_at < credit_at && credit_at < due_at);
    assert!(!html.contains(t("order.totals_empty")));

    value["tax_lines"] =
        json!([{ "id": "t1", "name": "VAT", "rate": "0.2", "amount": "8.00", "included": true }]);
    value["additional_tax_total"] = json!("0.00");
    value["included_tax_total"] = json!("8.00");
    value["amount_due"] = json!("0.00");
    let totals = parse(value).totals();
    assert!(totals.rows.iter().all(|r| r.label != "VAT"));
    let html = Owner::new().with(|| totals.view().to_html());
    assert!(html.contains("Includes USD 8.00 tax"));
    assert!(!html.contains("Amount due"));

    let mut plain = order("b", "placed", "paid");
    plain["additional_tax_total"] = json!("0.00");
    let html = Owner::new().with(|| parse(plain).totals().view().to_html());
    assert!(html.contains("No discounts, fees, or taxes on this order."));
}

fn shipped_item() -> Fulfillment {
    let mut value = fulfillment("fulfilled", "shipping");
    value["items"] = json!([
        { "id": "fi1", "line_item_id": "l1", "variant_id": "v1", "name": "Shirt", "quantity": 2, "status": "shipped" }
    ]);
    shipment(value)
}

fn sample_return(status: &str, quantity: i32) -> OrderReturn {
    serde_json::from_value(json!({
        "id": "r1", "number": "RET1", "status": status, "currency": "USD",
        "refund_total": "25.00", "refundable_total": "25.00", "restocked": 0,
        "lines": [{ "id": "rl1", "fulfillment_item_id": "fi1", "line_item_id": "l1",
            "quantity": quantity, "received_quantity": 0, "resellable_quantity": 0 }]
    }))
    .unwrap()
}

#[test]
fn a_partial_receipt_still_offers_receive() {
    let mut record = sample_return("received", 2);
    record.lines[0].received_quantity = 1;
    assert!(record.open_receive());
    record.lines[0].received_quantity = 2;
    assert!(!record.open_receive());
}

#[test]
fn returnable_units_ignore_canceled_returns() {
    let lines = parse(order("a", "placed", "paid")).items;
    let open = sample_return("requested", 1);
    let left = returnable(&[shipped_item()], &[open], &lines);
    assert_eq!(left.len(), 1);
    assert_eq!(
        (left[0].fulfillment_item_id.as_str(), left[0].left),
        ("fi1", 1)
    );
    let canceled = sample_return("canceled", 2);
    let left = returnable(&[shipped_item()], &[canceled], &lines);
    assert_eq!(left[0].left, 2);
}

#[test]
fn creating_a_return_sends_shipped_item_quantities() {
    Owner::new().with(|| {
        let lines = parse(order("a", "placed", "paid")).items;
        let items = returnable(&[shipped_item()], &[], &lines);
        let form = CreateReturn::new(&items);
        let call = form.call("a").unwrap();
        assert_eq!(call.path, "/orders/a/returns");
        assert_eq!(
            call.body.unwrap()["items"],
            json!([{ "fulfillment_item_id": "fi1", "quantity": 2 }])
        );
    });
}

#[test]
fn receiving_a_return_marks_units_resellable() {
    Owner::new().with(|| {
        let form = ReceiveReturn::new(&sample_return("approved", 2));
        let call = form.call("a", "r1").unwrap();
        assert_eq!(call.path, "/orders/a/returns/r1/receive");
        assert_eq!(
            call.body.unwrap()["items"],
            json!([{ "line_id": "rl1", "quantity": 2, "resellable": true }])
        );
    });
}

#[test]
fn refunding_a_return_defaults_to_the_refundable_total() {
    Owner::new().with(|| {
        let record = sample_return("received", 1);
        let form = RefundReturn::new(&record);
        assert_eq!(form.amount.get_untracked(), "25.00");
        form.amount.set("30.00".into());
        assert!(form.call("a", "r1", &record).is_none());
        form.amount.set("25.00".into());
        let call = form.call("a", "r1", &record).unwrap();
        assert_eq!(call.path, "/orders/a/returns/r1/refund");
        assert_eq!(
            call.body.unwrap(),
            json!({ "amount": "25.00", "refund_method": "original_payment" })
        );
    });
}

#[test]
fn return_refusals_use_their_copy() {
    let err = ecom_dashboard_core::ClientError::Api {
        status: 422,
        code: "quantity_exceeds_returnable".into(),
        message: "too many".into(),
        fields: Default::default(),
        details: json!({}),
    };
    assert_eq!(
        return_error(&err, t("returns.create_error"), &[]),
        t("error.quantity_exceeds_returnable")
    );
}

#[test]
fn a_retried_return_refund_reuses_its_key() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    fake.drop_next("POST /orders/a/returns/r1/refund");
    fake.reply(
        "POST /orders/a/returns/r1/refund",
        200,
        json!({
            "id": "r1", "number": "RET1", "status": "received", "currency": "USD",
            "refund_total": "25.00", "refundable_total": "0.00", "settlement_status": "pending",
            "lines": []
        }),
    );
    Owner::new().with(|| {
        let retries = Retries::new();
        let record = sample_return("received", 1);
        let call = RefundReturn::new(&record).call("a", "r1", &record).unwrap();
        assert!(block_on(retries.send::<OrderReturn>(&api, call.clone())).is_err());
        let done = block_on(retries.send::<OrderReturn>(&api, call)).unwrap();
        assert_eq!(done.settlement_status.as_deref(), Some("pending"));
        let keys: Vec<_> = fake
            .calls
            .borrow()
            .iter()
            .filter(|call| call.url.contains("/returns/r1/refund"))
            .map(|call| call.header("Idempotency-Key").unwrap().to_owned())
            .collect();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
    });
}
