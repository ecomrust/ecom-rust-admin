mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::api::Retries;
use ecom_rust_admin::locale::t;
use ecom_rust_admin::loyalty::{
    CardForm, CreditForm, GiftCard, Named, StoreCredit, Usage, card_rows, cards_path, credit_rows,
    credits_path, loyalty_error,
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

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

fn card() -> Value {
    json!({
        "id": "g1", "code": "holiday-1", "status": "active", "display_status": "active",
        "currency": "USD", "amount": "25.00", "amount_used": "0.00", "amount_remaining": "25.00",
        "customer_id": null, "customer": null, "expires_at": "2099-01-31T00:00:00.000Z",
        "expired": false, "redeemed_at": null, "can_be_deleted": true,
        "created_at": "2026-12-30T10:00:00Z", "updated_at": "2026-12-30T10:00:00Z",
        "usage": []
    })
}

fn credit() -> Value {
    json!({
        "id": "s1", "customer_id": "c1",
        "customer": { "id": "c1", "email": "ada@example.com", "full_name": "Ada Lovelace" },
        "currency": "USD", "amount": "10.00", "amount_used": "0.00", "amount_remaining": "10.00",
        "memo": "Sorry", "editable": true,
        "created_at": "2026-12-30T10:00:00Z", "updated_at": "2026-12-30T10:00:00Z"
    })
}

fn parse_card(value: Value) -> GiftCard {
    serde_json::from_value(value).unwrap()
}

fn parse_credit(value: Value) -> StoreCredit {
    serde_json::from_value(value).unwrap()
}

#[test]
fn issuing_a_gift_card_sends_only_filled_fields() {
    run(|fake, api| {
        let form = CardForm::new(None);
        form.amount.set("25".into());
        fake.reply("POST /gift_cards", 201, card());
        let issued = block_on(form.submit(&api, Retries::new())).unwrap();
        assert_eq!(issued.code, "holiday-1");
        assert_eq!(fake.bodies("POST /gift_cards")[0], json!({ "amount": "25" }));

        let form = CardForm::new(None);
        form.amount.set("10.50".into());
        form.code.set("Holiday-1".into());
        form.expires.set("2099-01-31".into());
        form.customer.set(Some(Named {
            id: "c1".into(),
            email: "ada@example.com".into(),
            full_name: None,
        }));
        fake.reply("POST /gift_cards", 201, card());
        assert!(block_on(form.submit(&api, Retries::new())).is_some());
        assert_eq!(
            fake.bodies("POST /gift_cards")[1],
            json!({ "amount": "10.50", "code": "Holiday-1", "expires_at": "2099-01-31", "customer_id": "c1" })
        );

        let form = CardForm::new(None);
        assert!(form.call().is_none());
        assert!(form.errors.with_untracked(|e| e.contains_key("amount")));
    });
}

#[test]
fn unused_gift_card_edits_send_only_changes() {
    run(|fake, api| {
        let stored = parse_card(card());
        let writer = perms(&["write_gift_cards"]);
        let reader = perms(&["read_gift_cards"]);
        assert!(stored.can_edit(&writer) && stored.can_cancel(&writer) && stored.can_delete(&writer));
        assert!(!stored.can_edit(&reader) && !stored.can_delete(&reader));

        let form = CardForm::new(Some(&stored));
        fake.reply("GET /gift_cards/g1", 200, card());
        assert_eq!(block_on(form.submit(&api, Retries::new())).unwrap().amount, "25.00");
        form.amount.set("30".into());
        form.expires.set(String::new());
        assert_eq!(
            form.call().unwrap().body.unwrap(),
            json!({ "amount": "30", "expires_at": null })
        );

        let mut used = stored.clone();
        used.amount_used = "5.00".into();
        used.usage = Some(vec![]);
        used.can_be_deleted = false;
        assert!(!used.can_edit(&writer) && !used.can_cancel(&writer) && !used.can_delete(&writer));

        let mut held = stored.clone();
        held.amount_used = "8.00".into();
        held.amount_remaining = "17.00".into();
        held.can_be_deleted = true;
        held.usage = Some(vec![Usage {
            id: "h1".into(),
            order_id: None,
            amount: "8.00".into(),
            status: "held".into(),
            created_at: "2026-12-30T10:00:00Z".into(),
        }]);
        assert!(!held.can_edit(&writer) && held.can_cancel(&writer) && held.can_delete(&writer));
        held.can_be_deleted = false;
        assert!(!held.can_cancel(&writer));

        let html = card_rows(vec![stored], &|p| format!("/admin/s1/{p}"), "UTC").to_html();
        assert!(html.contains("holiday-1") && html.contains("USD 25.00"));
        assert!(!html.contains("amount_used"));
        assert_eq!(
            cards_path("HOLI", None),
            "/gift_cards?limit=25&filter[search][contains]=HOLI"
        );
    });
}

#[test]
fn a_retried_gift_card_issue_reuses_its_key() {
    run(|fake, api| {
        let form = CardForm::new(None);
        form.amount.set("25".into());
        let retries = Retries::new();
        fake.drop_next("POST /gift_cards");
        assert!(block_on(form.submit(&api, retries)).is_none());
        fake.reply("POST /gift_cards", 201, card());
        assert!(block_on(form.submit(&api, retries)).is_some());
        let keys: Vec<_> = fake
            .calls
            .borrow()
            .iter()
            .filter(|call| call.method == "POST")
            .map(|call| call.header("Idempotency-Key").unwrap_or("").to_owned())
            .collect();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
        assert!(!keys[0].is_empty());
    });
}

#[test]
fn store_credit_issue_and_list_follow_the_kernel() {
    run(|fake, api| {
        let form = CreditForm::new(None);
        form.amount.set("10".into());
        assert!(form.call().is_none());
        form.customer.set(Some(Named {
            id: "c1".into(),
            email: "ada@example.com".into(),
            full_name: None,
        }));
        form.memo.set("Sorry".into());
        fake.reply("POST /customers/c1/store_credits", 201, credit());
        let issued = block_on(form.submit(&api, Retries::new())).unwrap();
        assert_eq!(issued.memo.as_deref(), Some("Sorry"));
        assert_eq!(
            fake.bodies("POST /customers/c1/store_credits")[0],
            json!({ "amount": "10", "memo": "Sorry" })
        );

        let writer = perms(&["write_store_credits"]);
        let reader = perms(&["read_store_credits"]);
        let row = parse_credit(credit());
        assert!(row.can_delete(&writer) && !row.can_delete(&reader));
        let html = credit_rows(vec![row], "UTC", true, Callback::new(|_| {})).to_html();
        assert!(html.contains("ada@example.com") && html.contains("Sorry") && html.contains("USD 10.00"));
        assert!(html.contains(t("credit.delete")));
        assert_eq!(credits_path(None), "/store_credits?limit=25");

        fake.reply(
            "DELETE /customers/c1/store_credits/s1",
            422,
            json!({ "error": { "code": "store_credit_in_use", "message": "used" } }),
        );
        let err = block_on(api.request::<Value>("DELETE", "/customers/c1/store_credits/s1", None)).unwrap_err();
        assert_eq!(
            loyalty_error(&err, "x", &[]),
            "This store credit has been used and cannot be deleted."
        );
    });
}

#[test]
fn a_retried_store_credit_issue_reuses_its_key() {
    run(|fake, api| {
        let form = CreditForm::new(Some(Named {
            id: "c1".into(),
            email: "ada@example.com".into(),
            full_name: None,
        }));
        form.amount.set("10".into());
        let retries = Retries::new();
        fake.drop_next("POST /customers/c1/store_credits");
        assert!(block_on(form.submit(&api, retries)).is_none());
        fake.reply("POST /customers/c1/store_credits", 201, credit());
        assert!(block_on(form.submit(&api, retries)).is_some());
        let keys: Vec<_> = fake
            .calls
            .borrow()
            .iter()
            .filter(|call| call.method == "POST")
            .map(|call| call.header("Idempotency-Key").unwrap_or("").to_owned())
            .collect();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0], keys[1]);
        assert!(!keys[0].is_empty());
    });
}
