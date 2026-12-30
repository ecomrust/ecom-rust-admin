mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::customers::{
    Address, AddressForm, Customer, CustomerForm, address_summary, customer_rows, customers_path,
    delete_action, delete_error, orders_path, profile,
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
        let action = |c: Customer, keys: &[&str]| {
            delete_action(
                RwSignal::new(c),
                std::sync::Arc::new(perms(keys)),
                false.into(),
                false.into(),
                RwSignal::new(false),
            )
            .to_html()
        };
        let writer = ["read_customers", "write_customers"];
        assert!(action(c.clone(), &writer).contains("Delete customer"));
        assert!(!action(c, &["read_customers"]).contains("Delete customer"));
        assert!(!action(parse(customer()), &writer).contains("Delete customer"));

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

#[test]
fn customer_edits_send_only_changes() {
    run(|fake, api| {
        let stored = parse(customer());
        let form = CustomerForm::new(Some(&stored));
        fake.reply("GET /customers/c1", 200, customer());
        assert_eq!(block_on(form.submit(&api)), Some(stored));
        assert_eq!(fake.keys(), ["GET /customers/c1"]);

        form.inputs.get("phone").set(String::new());
        form.inputs.get("email").set("grace@example.com".into());
        assert!(
            form.fields(false.into())
                .to_html()
                .contains(t("customers.email_moves"))
        );
        fake.reply("PATCH /customers/c1", 200, customer());
        assert!(block_on(form.submit(&api)).is_some());
        assert_eq!(
            fake.bodies("PATCH /customers/c1")[0],
            json!({ "email": "grace@example.com", "phone": null })
        );
        assert_eq!(orders_path("c1"), "/orders?filter[customer_id][eq]=c1");
    });
}

fn address() -> Value {
    json!({ "id": "a1", "label": "Home", "first_name": "Ada", "last_name": "Lovelace",
        "company": null, "address1": "1 Main", "address2": null, "city": "Austin",
        "postal_code": "78701", "country_code": "US", "state_code": "TX", "state_name": null,
        "phone": null, "is_default_billing": true, "is_default_shipping": true,
        "created_at": "2026-12-29T10:00:00Z", "updated_at": "2026-12-29T10:00:00Z" })
}

#[test]
fn adds_an_address() {
    run(|fake, api| {
        let form = AddressForm::new(None, false);
        assert!(
            form.fields(false.into())
                .to_html()
                .contains(t("address.form_help"))
        );
        assert!(form.call("c1").is_none());
        let errors = form.inputs.errors.get_untracked();
        assert_eq!(errors.len(), 6);
        for (key, value) in [
            ("first_name", "Ada"),
            ("last_name", "Lovelace"),
            ("address1", "1 Main"),
            ("city", "Austin"),
            ("postal_code", "78701"),
            ("country_code", "usa"),
        ] {
            form.inputs.get(key).set(value.into());
        }
        assert!(form.call("c1").is_none());
        assert_eq!(
            form.inputs.errors.get_untracked()["country_code"],
            t("taxes.country_invalid")
        );
        form.inputs.get("country_code").set("us".into());
        let plain = form.call("c1").unwrap().body.unwrap();
        assert!(plain.get("is_default_billing").is_none());
        assert!(plain.get("is_default_shipping").is_none());
        form.default.set(true);
        fake.reply(
            "POST /customers/c1/addresses",
            422,
            refusal("label_taken", "label", "is already used"),
        );
        assert!(block_on(form.submit(&api, "c1")).is_err());
        assert_eq!(
            form.inputs.errors.get_untracked()["label"],
            t("error.label_taken")
        );
        fake.reply("POST /customers/c1/addresses", 201, address());
        assert!(block_on(form.submit(&api, "c1")).unwrap());
        assert_eq!(
            fake.bodies("POST /customers/c1/addresses")[1],
            json!({ "label": null, "first_name": "Ada", "last_name": "Lovelace",
                "address1": "1 Main", "address2": null, "city": "Austin", "state_code": null,
                "postal_code": "78701", "country_code": "US",
                "is_default_billing": true, "is_default_shipping": true })
        );
        assert!(AddressForm::new(None, true).default.get_untracked());
    });
}

#[test]
fn address_edits_keep_untouched_values() {
    run(|fake, api| {
        let mut stored: Address = serde_json::from_value(address()).unwrap();
        let html = address_summary(&stored).to_html();
        for text in ["Home", "Default", "Ada Lovelace", "Austin, TX, 78701", "US"] {
            assert!(html.contains(text), "{text}");
        }
        stored.is_default_billing = false;
        stored.postal_code = None;
        assert!(
            address_summary(&stored)
                .to_html()
                .contains("Default shipping")
        );
        let form = AddressForm::new(Some(&stored), false);
        assert!(!block_on(form.submit(&api, "c1")).unwrap());
        assert!(fake.keys().is_empty());

        form.inputs.get("city").set("Dallas".into());
        let call = form.call("c1").unwrap();
        assert_eq!(
            (call.method, call.path.as_str()),
            ("PATCH", "/customers/c1/addresses/a1")
        );
        assert_eq!(call.body.unwrap(), json!({ "city": "Dallas" }));

        form.inputs.get("country_code").set("CA".into());
        form.default.set(true);
        assert_eq!(
            form.call("c1").unwrap().body.unwrap(),
            json!({ "city": "Dallas", "country_code": "CA", "state_code": "TX",
                "is_default_billing": true, "is_default_shipping": true })
        );
    });
}

#[test]
fn a_retried_save_keeps_other_peoples_edits() {
    run(|fake, api| {
        let form = CustomerForm::new(Some(&parse(customer())));
        form.inputs.get("phone").set("555-0199".into());
        let mut now = customer();
        now["first_name"] = json!("Newer");
        fake.reply(
            "PATCH /customers/c1",
            503,
            json!({ "error": { "code": "unavailable", "message": "later" } }),
        );
        fake.reply("GET /customers/c1", 200, now.clone());
        assert_eq!(
            block_on(form.save(&api)).unwrap_err(),
            Some(parse(now.clone()))
        );
        assert_eq!(
            form.call().unwrap().body.unwrap(),
            json!({ "phone": "555-0199" })
        );

        // A write that landed moves its own field on, so undoing it is sent.
        now["phone"] = json!("555-0199");
        fake.drop_next("PATCH /customers/c1");
        fake.reply("GET /customers/c1", 200, now.clone());
        assert!(block_on(form.save(&api)).is_err());
        // Nothing left to send: show the customer the kernel holds, including later edits.
        now["last_name"] = json!("Byron");
        now["full_name"] = json!("Newer Byron");
        fake.reply("GET /customers/c1", 200, now.clone());
        assert_eq!(block_on(form.save(&api)).unwrap(), parse(now.clone()));
        form.inputs.get("phone").set("555-0100".into());
        assert_eq!(
            form.call().unwrap().body.unwrap(),
            json!({ "phone": "555-0100" })
        );

        let stored: Address = serde_json::from_value(address()).unwrap();
        let form = AddressForm::new(Some(&stored), false);
        form.inputs.get("city").set("Dallas".into());
        let mut now = address();
        now["address1"] = json!("2 Main");
        now["is_default_billing"] = json!(false);
        now["is_default_shipping"] = json!(false);
        fake.drop_next("PATCH /customers/c1/addresses/a1");
        fake.reply("GET /customers/c1/addresses/a1", 200, now.clone());
        assert!(block_on(form.submit(&api, "c1")).is_err());
        assert_eq!(
            form.call("c1").unwrap().body.unwrap(),
            json!({ "city": "Dallas" })
        );

        now["city"] = json!("Dallas");
        fake.drop_next("PATCH /customers/c1/addresses/a1");
        fake.reply("GET /customers/c1/addresses/a1", 200, now);
        assert!(block_on(form.submit(&api, "c1")).is_err());
        form.inputs.get("city").set("Austin".into());
        assert_eq!(
            form.call("c1").unwrap().body.unwrap(),
            json!({ "city": "Austin" })
        );
    });
}

#[test]
fn changing_the_state_clears_a_stored_state_name() {
    run(|_, _| {
        let mut stored: Address = serde_json::from_value(address()).unwrap();
        stored.state_code = None;
        stored.state_name = Some("Texas".into());
        let form = AddressForm::new(Some(&stored), false);
        form.inputs.get("city").set("Dallas".into());
        assert_eq!(
            form.call("c1").unwrap().body.unwrap(),
            json!({ "city": "Dallas" })
        );
        form.inputs.get("state_code").set("CA".into());
        assert_eq!(
            form.call("c1").unwrap().body.unwrap(),
            json!({ "city": "Dallas", "state_code": "CA", "state_name": null })
        );
    });
}
