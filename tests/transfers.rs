mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::inventory::VariantPick;
use ecom_rust_admin::transfers::{
    CreateForm, ItemsForm, ReceiveForm, ShipFailure, Transfer, cancel, cancel_message, item_table,
    over_received, transfer_rows, transfers_path,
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

fn transfer(status: &str, quantity: i32) -> Value {
    let received = if status == "received" { quantity } else { 0 };
    json!({ "id": "t1", "number": "T1", "status": status, "source_location_id": "a",
        "source_location_name": "Main", "destination_location_id": "b",
        "destination_location_name": "Outlet", "reference": null, "notes": null,
        "shipped_at": null, "received_at": null, "close_reason": null,
        "quantity_shipped": quantity, "quantity_received": received,
        "editable": status == "draft", "created_at": "2026-12-29T05:56:10.000Z",
        "items": [{ "id": "i1", "variant_id": "v1", "product_id": "p1", "variant_name": "Mug",
            "variant_sku": "MUG", "options_text": "", "quantity_shipped": quantity,
            "quantity_received": received, "quantity_rejected": 0,
            "outstanding": quantity - received, "quantity_over": 0 }] })
}

fn parse(value: Value) -> Transfer {
    serde_json::from_value(value).unwrap()
}

fn pick(id: &str) -> VariantPick {
    VariantPick {
        id: id.into(),
        product_name: "Cup".into(),
        sku: None,
        options_text: String::new(),
    }
}

#[test]
fn transfer_actions_follow_status_and_permission() {
    let writer = Permissions::new(["write_stock".to_owned()]);
    let reader = Permissions::new(["read_stock".to_owned()]);
    let draft = parse(transfer("draft", 2));
    assert!(draft.can_edit(&writer) && !draft.can_edit(&reader) && !draft.can_receive(&writer));
    for status in ["in_transit", "partially_received"] {
        let moving = parse(transfer(status, 2));
        assert!(
            moving.can_receive(&writer)
                && !moving.can_receive(&reader)
                && !moving.can_edit(&writer)
        );
    }
    for status in ["received", "over_received", "canceled"] {
        let done = parse(transfer(status, 2));
        assert!(!done.can_receive(&writer) && !done.can_edit(&writer));
    }
}

#[test]
fn transfer_lists_and_items_render() {
    assert_eq!(
        transfers_path("T1", Some("c")),
        "/stock_transfers?limit=25&filter[search][contains]=T1&cursor=c"
    );
    Owner::new().with(|| {
        let mut listed = transfer("in_transit", 3);
        listed.as_object_mut().unwrap().remove("items");
        let html =
            transfer_rows(vec![parse(listed)], &|p| format!("/admin/s1/{p}"), "UTC").to_html();
        assert!(html.contains(r#"href="/admin/s1/transfers/t1""#));
        assert!(html.contains("Outlet") && html.contains("None"));
        let html = item_table(&parse(transfer("received", 3))).to_html();
        assert!(html.contains("Mug") && html.contains("1 item"));
        for status in ["in_transit", "partially_received"] {
            assert!(
                item_table(&parse(transfer(status, 3)))
                    .to_html()
                    .contains("Outstanding")
            );
        }
        for status in ["draft", "received", "over_received", "canceled"] {
            assert!(
                !item_table(&parse(transfer(status, 3)))
                    .to_html()
                    .contains("Outstanding")
            );
        }
        let mut empty = parse(transfer("draft", 1));
        empty.items.clear();
        assert!(
            item_table(&empty)
                .to_html()
                .contains("No items on this transfer")
        );
    });
}

#[test]
fn creating_a_transfer_needs_two_locations() {
    run(|fake, api| {
        let form = CreateForm::default();
        form.source.set("a".into());
        form.destination.set("a".into());
        assert!(block_on(form.submit(&api)).is_none());
        assert_eq!(
            form.errors.get_untracked()["destination_location_id"],
            "Choose two different locations."
        );
        form.destination.set("b".into());
        form.variant.set_value(Some("v1".into()));
        fake.reply("POST /stock_transfers", 201, transfer("draft", 1));
        assert_eq!(block_on(form.submit(&api)).unwrap().id, "t1");
        assert_eq!(
            fake.bodies("POST /stock_transfers")[0],
            json!({ "source_location_id": "a", "destination_location_id": "b",
                "items": [{ "variant_id": "v1", "quantity_shipped": 1 }] })
        );
    });
}

#[test]
fn shipping_saves_unsaved_items_first() {
    run(|fake, api| {
        let form = ItemsForm::new(&parse(transfer("draft", 2)));
        assert!(!form.dirty());
        assert!(!form.add(pick("v1")));
        assert!(form.add(pick("v2")));
        assert!(form.dirty());
        let rows = form.rows.get_untracked();
        rows[1].quantity.set("0".into());
        assert_eq!(block_on(form.ship(&api, "t1")), Err(ShipFailure::Items));
        assert!(form.errors.get_untracked().contains_key("v2"));
        assert!(fake.keys().is_empty());

        rows[1].quantity.set("4".into());
        fake.reply("PATCH /stock_transfers/t1", 200, transfer("draft", 6));
        fake.reply(
            "POST /stock_transfers/t1/mark_in_transit",
            422,
            json!({ "error": { "code": "insufficient_stock", "message": "short" } }),
        );
        let Err(ShipFailure::Refused { error, saved }) = block_on(form.ship(&api, "t1")) else {
            panic!("shipping should be refused");
        };
        assert_eq!(error.code(), "insufficient_stock");
        assert_eq!(saved.unwrap().quantity_shipped, 6);
        assert_eq!(
            fake.bodies("PATCH /stock_transfers/t1")[0],
            json!({ "items": [{ "variant_id": "v1", "quantity_shipped": 2 },
                { "variant_id": "v2", "quantity_shipped": 4 }] })
        );
        assert!(!form.dirty());

        fake.reply(
            "POST /stock_transfers/t1/mark_in_transit",
            200,
            transfer("in_transit", 2),
        );
        assert_eq!(
            block_on(form.ship(&api, "t1")).unwrap().status,
            "in_transit"
        );
        assert_eq!(fake.keys().len(), 3);

        form.remove("v1");
        form.remove("v2");
        assert_eq!(block_on(form.ship(&api, "t1")), Err(ShipFailure::Items));
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some("Add at least one item to this transfer first.")
        );
        assert!(form.add(pick("v1")));
        assert_eq!(form.error.get_untracked(), None);
    });
}

#[test]
fn receiving_and_canceling_send_their_choices() {
    run(|fake, api| {
        let form = ReceiveForm::new(&parse(transfer("in_transit", 5)));
        let (_, value) = form.lines.get_value()[0].clone();
        assert_eq!(value.get_untracked(), "5");
        assert!(over_received("6", 5) && !over_received("5", 5));
        value.set("0".into());
        assert!(block_on(form.submit(&api, "t1")).is_none());
        value.set("-1".into());
        assert!(block_on(form.submit(&api, "t1")).is_none());
        assert!(form.errors.get_untracked().contains_key("i1"));
        value.set("5".into());
        fake.reply(
            "POST /stock_transfers/t1/stock_receipts",
            201,
            json!({ "id": "r1", "stock_transfer": transfer("received", 5) }),
        );
        assert_eq!(
            block_on(form.submit(&api, "t1")).unwrap().status,
            "received"
        );
        assert_eq!(
            fake.bodies("POST /stock_transfers/t1/stock_receipts")[0],
            json!({ "items": [{ "line_id": "i1", "quantity_accepted": 5 }] })
        );

        fake.reply(
            "POST /stock_transfers/t1/cancel",
            200,
            transfer("canceled", 5),
        );
        assert_eq!(
            block_on(cancel(&api, "t1", "write_off", " "))
                .unwrap()
                .status,
            "canceled"
        );
        assert_eq!(
            fake.bodies("POST /stock_transfers/t1/cancel")[0],
            json!({ "on_in_transit": "write_off", "reason": null })
        );
        assert_eq!(
            cancel_message("restock"),
            "Stock still in transit will be restocked at the source. This cannot be undone."
        );
    });
}
