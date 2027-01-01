mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{ClientError, Permissions, StoreClient};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_delivery::{
    Method, MethodForm, Zone, ZoneForm, country_codes, method_details, method_rows, methods,
    zone_rows,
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

fn method(kind: &str) -> Value {
    let digital = kind == "digital";
    json!({ "id": "m1", "name": if digital { "Digital delivery" } else { "Express" },
        "code": null, "is_default": false, "fulfillment_type": kind,
        "delivery_profile_id": "p1", "delivery_zone_id": if digital { Value::Null } else { json!("z1") },
        "delivery_zone": if digital { Value::Null } else { json!({ "id": "z1", "name": "North" }) },
        "calculator": { "kind": if digital { "digital_delivery" } else { "per_item" },
            "amount": "2.50", "currency": "USD" },
        "estimated_transit_business_days_min": if digital { Value::Null } else { json!(2) },
        "estimated_transit_business_days_max": if digital { Value::Null } else { json!(4) },
        "storefront_visible": true, "editable": !digital })
}

fn parse(value: Value) -> Method {
    serde_json::from_value(value).unwrap()
}

#[test]
fn zones_take_comma_separated_country_codes() {
    assert_eq!(
        country_codes(" us, CA ,,us"),
        Some(vec!["US".to_owned(), "CA".to_owned()])
    );
    for bad in ["", " , ", "USA", "U1", "US CA"] {
        assert_eq!(country_codes(bad), None, "{bad}");
    }
    run(|fake, api| {
        let form = ZoneForm::new(None);
        assert_eq!(block_on(form.submit(&api, None)), None);
        assert_eq!(form.errors.get_untracked().len(), 2);
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("delivery.zone_save_error"))
        );
        assert!(fake.keys().is_empty());

        form.name.set(" North ".into());
        form.members.set("us,ca".into());
        let zone = json!({ "id": "z1", "name": "North", "members": ["CA", "US"] });
        fake.reply("POST /delivery_zones", 201, zone.clone());
        let created = block_on(form.submit(&api, None)).unwrap();
        assert_eq!(
            fake.bodies("POST /delivery_zones"),
            [json!({ "name": "North", "members": ["US", "CA"] })]
        );

        let edit = ZoneForm::new(Some(&created));
        assert_eq!(edit.members.get_untracked(), "CA, US");
        fake.reply(
            "PATCH /delivery_zones/z1",
            409,
            json!({ "error": { "code": "name_taken", "message": "taken" } }),
        );
        assert_eq!(block_on(edit.submit(&api, Some("z1"))), None);
        assert_eq!(
            edit.errors.get_untracked()["name"],
            "That name is already in use. Choose another name."
        );
        let rows: Vec<Zone> = vec![serde_json::from_value(zone).unwrap()];
        let html = zone_rows(rows, &|p| format!("/admin/s1/{p}")).to_html();
        assert!(html.contains(r#"href="/admin/s1/settings/delivery?zone=z1""#));
    });
}

#[test]
fn methods_send_flat_and_per_item_rates() {
    run(|fake, api| {
        let form = MethodForm::new(None);
        form.name.set("Express".into());
        form.amount.set("abc".into());
        form.min.set("5".into());
        form.max.set("3".into());
        assert_eq!(form.call(None), None);
        let errors = form.errors.get_untracked();
        assert!(errors.contains_key("calculator"));
        assert!(errors.contains_key("estimated_transit_business_days_max"));

        form.amount.set("4.00".into());
        form.min.set(String::new());
        form.max.set(String::new());
        fake.reply("POST /delivery_methods", 201, method("shipping"));
        assert!(block_on(form.submit(&api, None)).is_some());
        assert_eq!(
            fake.bodies("POST /delivery_methods"),
            [
                json!({ "name": "Express", "fulfillment_type": "shipping", "delivery_zone_id": null,
                "calculator": { "kind": "flat_rate", "amount": "4.00" },
                "estimated_transit_business_days_min": null,
                "estimated_transit_business_days_max": null, "storefront_visible": true })
            ]
        );

        let edit = MethodForm::new(Some(&parse(method("shipping"))));
        edit.visible.set(false);
        fake.reply(
            "PATCH /delivery_methods/m1",
            422,
            json!({ "error": { "code": "validation_error", "message": "invalid",
                "fields": { "calculator": ["amount must be a non-negative decimal"] } } }),
        );
        assert_eq!(block_on(edit.submit(&api, Some("m1"))), None);
        let sent = &fake.bodies("PATCH /delivery_methods/m1")[0];
        assert_eq!(
            sent["calculator"],
            json!({ "kind": "per_item", "amount": "2.50" })
        );
        assert_eq!(sent["delivery_zone_id"], "z1");
        assert_eq!(sent["estimated_transit_business_days_max"], 4);
        assert_eq!(sent["storefront_visible"], false);
        assert!(edit.errors.get_untracked().contains_key("calculator"));
    });
}

#[test]
fn methods_follow_permissions_and_digital_stays_read_only() {
    run(|fake, api| {
        assert_eq!(
            block_on(methods(&api, &perms(&["read_settings"]))),
            Ok(None)
        );
        assert!(fake.keys().is_empty());
        fake.reply(
            "GET /delivery_methods",
            200,
            json!({ "data": [method("shipping"), method("digital")], "meta": { "has_more": false } }),
        );
        let reader = perms(&["read_delivery_methods"]);
        let rows = block_on(methods(&api, &reader)).unwrap().unwrap();
        let writer = perms(&["write_delivery_methods"]);
        assert!(rows[0].can_edit(&writer));
        assert!(!rows[0].can_edit(&reader));
        assert!(!rows[1].can_edit(&writer));

        let details = method_details(&rows[1]).to_html();
        assert!(details.contains(t("delivery.digital_note")));
        let html = method_rows(rows, &|p| format!("/admin/s1/{p}")).to_html();
        assert_eq!(html.matches("settings/delivery/methods/").count(), 1);
        assert!(html.contains("USD 2.50") && html.contains("per item"));
        assert!(html.contains("2–4") && html.contains("Read-only"));
    });
}

#[test]
fn header_actions_wait_for_their_list() {
    use ecom_rust_admin::api::Page;
    use ecom_rust_admin::inventory::list_action;
    use ecom_rust_admin::products::header_action;
    use ecom_rust_admin::ui::Load;
    Owner::new().with(|| {
        let list = Load::<Vec<u8>>::idle();
        let shown = header_action(list, true);
        assert!(!shown.get_untracked());
        list.state.set(Some(Ok(vec![])));
        assert!(!shown.get_untracked());
        list.state.set(Some(Ok(vec![1])));
        assert!(shown.get_untracked());
        list.state
            .set(Some(Err(ClientError::Network("down".into()))));
        assert!(shown.get_untracked());

        let paged = Load::<Page<u8>>::idle();
        let shown = list_action(paged, true, Signal::from(false));
        assert!(!shown.get_untracked());
        paged.state.set(Some(Ok(Page {
            data: vec![1],
            meta: Default::default(),
        })));
        assert!(shown.get_untracked());
        paged
            .state
            .set(Some(Err(ClientError::Network("down".into()))));
        assert!(shown.get_untracked());
    });
}

#[test]
fn transit_days_name_a_single_bound() {
    let mut m = parse(method("shipping"));
    for (min, max, want) in [
        (Some(2), Some(4), "2–4"),
        (Some(3), Some(3), "3"),
        (Some(3), None, "3+"),
        (None, Some(3), "Up to 3"),
        (None, None, "None"),
    ] {
        m.estimated_transit_business_days_min = min;
        m.estimated_transit_business_days_max = max;
        assert_eq!(m.transit(), want);
    }
}

#[test]
fn pickup_methods_send_their_locations() {
    run(|fake, api| {
        let form = MethodForm::new(None);
        form.name.set("Counter".into());
        form.amount.set("0".into());
        form.zone.set("z1".into());
        form.delivery.set("pickup".into());
        assert_eq!(form.call(None), None);
        assert!(
            form.errors
                .get_untracked()
                .contains_key("stock_location_ids")
        );
        form.locations.set(vec!["l1".into()]);
        let mut pickup = method("pickup");
        pickup["delivery_zone"] = Value::Null;
        pickup["delivery_zone_id"] = Value::Null;
        pickup["stock_location_ids"] = json!(["l1"]);
        fake.reply("POST /delivery_methods", 201, pickup.clone());
        let created = block_on(form.submit(&api, None)).unwrap();
        let sent = &fake.bodies("POST /delivery_methods")[0];
        assert_eq!(sent["fulfillment_type"], "pickup");
        assert_eq!(sent["delivery_zone_id"], Value::Null);
        assert_eq!(sent["stock_location_ids"], json!(["l1"]));

        let details = method_details(&created).to_html();
        assert!(details.contains("Pickup locations") && !details.contains("Everywhere"));
        let edit = MethodForm::new(Some(&created));
        assert_eq!(edit.delivery.get_untracked(), "pickup");
        edit.delivery.set("shipping".into());
        let body = edit.call(Some("m1")).unwrap().body.unwrap();
        assert_eq!(body["fulfillment_type"], "shipping");
        assert!(body.get("stock_location_ids").is_none());
    });
}
