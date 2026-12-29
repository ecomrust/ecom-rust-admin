mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::customers::{
    Customer, CustomerForm, customer_rows, customers_path, delete_error, profile,
};
use ecom_rust_admin::locale::t;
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

fn customer() -> Value {
    json!({ "id": "c1", "email": "ada@example.com", "first_name": "Ada", "last_name": "Lovelace",
        "full_name": "Ada Lovelace", "phone": "555-0100", "default_billing_address_id": null,
        "default_shipping_address_id": null, "orders_count": 2, "total_spent": "1,234.50",
        "currency": "USD", "last_order_completed_at": "2026-12-29T11:00:00Z",
        "created_at": "2026-12-29T10:00:00Z", "updated_at": "2026-12-29T10:00:00Z",
        "can_be_deleted": false })
}

fn parse(value: Value) -> Customer {
    serde_json::from_value(value).unwrap()
}

fn refusal(code: &str, field: &str, message: &str) -> Value {
    json!({ "error": { "code": code, "message": "no", "fields": { field: [message] } } })
}

#[test]
fn lists_and_searches_customers() {
    run(|_, _| {
        assert_eq!(customers_path(" ", None), "/customers?limit=25");
        assert_eq!(
            customers_path("ada l", Some("c9")),
            "/customers?limit=25&filter[search][contains]=ada%20l&cursor=c9"
        );
        let mut bare = parse(customer());
        bare.id = "c2".into();
        bare.full_name = None;
        bare.phone = None;
        bare.last_order_completed_at = None;
        let html = customer_rows(
            vec![parse(customer()), bare.clone()],
            &|p| format!("/admin/s1/{p}"),
            "UTC",
        )
        .to_html();
        assert!(html.contains(r#"href="/admin/s1/customers/c1""#));
        for text in [
            "Email",
            "Name",
            "Orders",
            "Total spent",
            "Created",
            "Ada Lovelace",
            "1,234.50",
            "None",
            "2026-12-29T10:00:00Z",
        ] {
            assert!(html.contains(text), "{text}");
        }
        let shown = profile(&parse(customer()), "UTC").to_html();
        assert!(shown.contains("555-0100") && shown.contains("Last order"));
        assert!(!shown.contains(t("customers.bare")));
        assert!(
            profile(&bare, "UTC")
                .to_html()
                .contains(t("customers.bare"))
        );
    });
}

#[test]
fn creates_a_customer() {
    run(|fake, api| {
        let form = CustomerForm::new(None);
        let inputs = form.inputs;
        let html = form.fields(false.into()).to_html();
        assert!(html.contains("Name and phone are optional."));
        assert!(html.contains("First name (optional)") && html.contains("Phone (optional)"));
        assert!(
            form.fields(true.into())
                .to_html()
                .contains("Loading customer details")
        );

        assert!(block_on(form.submit(&api)).is_none());
        assert_eq!(
            inputs.errors.get_untracked()["email"],
            t("customers.required")
        );
        assert_eq!(
            inputs.error.get_untracked().as_deref(),
            Some(t("customers.save_error"))
        );
        inputs.get("email").set("ada".into());
        inputs.get("phone").set("1".repeat(256));
        assert!(block_on(form.submit(&api)).is_none());
        let errors = inputs.errors.get_untracked();
        assert_eq!(errors["email"], t("customers.email_invalid"));
        assert_eq!(errors["phone"], t("customers.too_long"));
        assert!(fake.keys().is_empty());

        inputs.get("email").set(" Ada@Example.com ".into());
        inputs.get("first_name").set(" Ada ".into());
        inputs.get("phone").set(String::new());
        fake.reply(
            "POST /customers",
            422,
            refusal("validation_error", "email", "is already used"),
        );
        assert!(block_on(form.submit(&api)).is_none());
        assert_eq!(
            inputs.errors.get_untracked()["email"],
            t("customers.email_taken")
        );
        fake.reply("POST /customers", 201, customer());
        assert_eq!(block_on(form.submit(&api)).unwrap().id, "c1");
        assert_eq!(
            fake.bodies("POST /customers")[1],
            json!({ "email": "ada@example.com", "first_name": "Ada", "last_name": null, "phone": null })
        );
    });
}

#[test]
fn only_deletable_customers_offer_delete() {
    run(|fake, api| {
        let mut c = parse(customer());
        let writer = perms(&["read_customers", "write_customers"]);
        assert!(!c.can_delete(&writer));
        c.can_be_deleted = true;
        assert!(c.can_delete(&writer));
        assert!(!c.can_delete(&perms(&["read_customers"])));

        fake.reply(
            "DELETE /customers/c1",
            422,
            json!({ "error": { "code": "customer_has_orders", "message": "Customer has orders" } }),
        );
        let err = block_on(api.request::<Value>("DELETE", "/customers/c1", None)).unwrap_err();
        assert_eq!(
            delete_error(&err),
            "This customer has orders, so the account cannot be deleted."
        );
    });
}
