mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::{Permissions, StoreClient};
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_locations::{
    Location, LocationForm, all_locations, can_write, delete, location_details, location_rows,
    locations_path,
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

fn location(default: bool) -> Value {
    json!({ "id": "l1", "name": "Main", "kind": "store", "is_default": default, "active": true,
        "company": null, "address1": "1 Main", "address2": null, "city": "Austin",
        "state_code": "TX", "state_name": "Texas", "postal_code": "78701", "country_code": "US",
        "phone": null, "pickup_enabled": false, "pickup_stock_policy": "local",
        "pickup_ready_in_minutes": null, "pickup_instructions": null, "returns_enabled": true })
}

fn parse(value: Value) -> Location {
    serde_json::from_value(value).unwrap()
}

#[test]
fn locations_are_created_with_pickup() {
    run(|fake, api| {
        let form = LocationForm::new(None);
        form.address[5].set("USA".into());
        assert_eq!(form.call(), None);
        let errors = form.errors.get_untracked();
        assert!(errors.contains_key("name") && errors.contains_key("country_code"));
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(t("locations.save_error"))
        );

        form.name.set("  Front   desk ".into());
        form.kind.set("store".into());
        form.address[2].set("Austin".into());
        form.address[5].set("us".into());
        form.instructions.set("Ring the bell".into());
        let body = form.call().unwrap().body.unwrap();
        assert!(body.get("pickup_instructions").is_none());
        form.pickup.set(true);
        fake.reply("POST /stock_locations", 201, location(false));
        assert!(block_on(form.submit(&api)).is_some());
        assert_eq!(
            fake.bodies("POST /stock_locations"),
            [
                json!({ "name": "Front desk", "kind": "store", "active": true,
                "pickup_enabled": true, "pickup_instructions": "Ring the bell",
                "city": "Austin", "country_code": "US" })
            ]
        );
    });
}

#[test]
fn location_edits_send_only_changes() {
    run(|fake, api| {
        let stored = parse(location(false));
        let form = LocationForm::new(Some(&stored));
        assert_eq!(block_on(form.submit(&api)), Some(stored.clone()));
        assert!(fake.keys().is_empty());

        form.pickup.set(true);
        form.address[3].set("CA".into());
        form.address[0].set(String::new());
        let call = form.call().unwrap();
        assert_eq!(call.method, "PATCH");
        assert_eq!(
            call.body.unwrap(),
            json!({ "pickup_enabled": true, "state_code": "CA", "state_name": null, "address1": null })
        );

        fake.reply(
            "PATCH /stock_locations/l1",
            409,
            json!({ "error": { "code": "name_taken", "message": "taken" } }),
        );
        assert_eq!(block_on(form.submit(&api)), None);
        assert_eq!(form.errors.get_untracked()["name"], t("error.name_taken"));

        let mut long = location(true);
        long["name"] = json!("x".repeat(300));
        let form = LocationForm::new(Some(&parse(long)));
        form.active.set(false);
        form.pickup.set(true);
        assert_eq!(
            form.call().unwrap().body.unwrap(),
            json!({ "pickup_enabled": true })
        );
        let html = form.fields(RwSignal::new(false)).to_html();
        assert!(html.contains(t("locations.default_kept")));
    });
}

#[test]
fn location_lists_page_and_follow_permissions() {
    run(|fake, api| {
        let perms = |k: &str| Permissions::new([k.to_owned()]);
        assert!(can_write(&perms("write_settings")));
        assert!(!can_write(&perms("write_stock")));
        assert_eq!(
            locations_path("aus", Some("c1")),
            "/stock_locations?limit=25&filter[search][contains]=aus&cursor=c1"
        );
        fake.reply(
            "GET /stock_locations?limit=100",
            200,
            json!({ "data": [location(true)], "meta": { "next_cursor": "l1" } }),
        );
        let mut open = location(false);
        open["pickup_enabled"] = json!(true);
        open["pickup_instructions"] = json!("Side door");
        fake.reply(
            "GET /stock_locations?limit=100&cursor=l1",
            200,
            json!({ "data": [open], "meta": { "next_cursor": null } }),
        );
        let rows = block_on(all_locations(&api)).unwrap();
        assert!(!rows[0].offers_pickup() && rows[1].offers_pickup());
        let details = location_details(&rows[1]).to_html();
        assert!(details.contains("Texas") && details.contains("Side door"));
        let html = location_rows(rows, &|p| format!("/admin/s1/{p}")).to_html();
        assert!(html.contains(r#"href="/admin/s1/settings/stock-locations?edit=l1""#));
        assert!(html.contains("Austin") && html.contains("Offered") && html.contains("Default"));

        fake.reply(
            "DELETE /stock_locations/l1",
            422,
            json!({ "error": { "code": "default_location", "message": "kept" } }),
        );
        assert_eq!(
            block_on(delete(&api, "l1")),
            Err(t("locations.default_kept").into())
        );
    });
}

#[test]
fn closed_locations_do_not_offer_pickup() {
    run(|_, _| {
        let mut closed = location(false);
        closed["pickup_enabled"] = json!(true);
        closed["active"] = json!(false);
        let rows = vec![parse(closed)];
        let href = |p: &str| format!("/admin/s1/{p}");
        let list = location_rows(rows.clone(), &href).to_html();
        assert!(
            list.contains("Not offered") && !list.replace("Not offered", "").contains("Offered")
        );
        let details = location_details(&rows[0]).to_html();
        assert!(
            details.contains("Not offered")
                && !details.replace("Not offered", "").contains("Offered")
        );
    });
}
