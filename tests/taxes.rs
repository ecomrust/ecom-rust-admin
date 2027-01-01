mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::StoreClient;
use ecom_rust_admin::locale::t;
use ecom_rust_admin::product_form::ProductForm;
use ecom_rust_admin::settings_taxes::{
    CategoryForm, Market, ModeForm, RateForm, TaxCategory, TaxRate, category_rows, default_market,
    fraction, percent, rate_rows, tax_error,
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

fn market(inclusive: bool) -> Value {
    json!({ "id": "m1", "name": "Default", "currency": "USD", "is_default": true,
        "tax_inclusive": inclusive, "default_country_code": "US", "return_window_days": null })
}

fn category(id: &str, name: &str, default: bool) -> Value {
    json!({ "id": id, "name": name, "description": null, "tax_code": null, "is_default": default })
}

fn rate() -> Value {
    json!({ "id": "r1", "name": "Sales", "rate": "0.0825", "tax_category_id": "c1",
        "country_code": "US", "state_code": "TX", "show_rate_in_label": true })
}

fn categories() -> Vec<TaxCategory> {
    serde_json::from_value(json!([
        category("c1", "Default", true),
        category("c2", "Food", false)
    ]))
    .unwrap()
}

#[test]
fn percentages_convert_with_decimal_arithmetic() {
    for (typed, stored) in [
        ("8.25", "0.0825"),
        ("10", "0.1"),
        ("0", "0"),
        ("0.01", "0.0001"),
        ("100", "1"),
        ("250.5", "2.505"),
        ("007.50", "0.075"),
    ] {
        assert_eq!(fraction(typed).as_deref(), Some(stored), "{typed}");
    }
    assert_eq!(percent("0.0825"), "8.25");
    assert_eq!(percent("0.1"), "10");
    assert_eq!(percent("0"), "0");
    assert_eq!(percent("2.505"), "250.5");
    for bad in ["", "-1", "abc", "8.125", "100000", "1e2"] {
        assert_eq!(fraction(bad), None, "{bad}");
    }
}

#[test]
fn tax_mode_writes_the_default_market() {
    run(|fake, api| {
        let mut other = market(true);
        other["id"] = json!("m0");
        other["is_default"] = json!(false);
        fake.reply(
            "GET /markets",
            200,
            json!({ "data": [other, market(false)] }),
        );
        let found: Market = block_on(default_market(&api)).unwrap();
        assert_eq!(found.id, "m1");
        let form = ModeForm::new(&found);
        assert_eq!(form.mode.get_untracked(), "exclusive");
        form.mode.set("inclusive".into());
        fake.reply("PATCH /markets/m1", 200, market(true));
        assert!(block_on(form.submit(&api, "m1")).unwrap().tax_inclusive);
        assert_eq!(
            fake.bodies("PATCH /markets/m1"),
            [json!({ "tax_inclusive": true })]
        );
        fake.drop_next("PATCH /markets/m1");
        assert_eq!(block_on(form.submit(&api, "m1")), None);
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some(
                "Could not save the tax mode. Retry, or reload the page to see the current value."
            )
        );
    });
}

#[test]
fn categories_and_rates_save_and_list() {
    run(|fake, api| {
        let form = CategoryForm::new(None);
        assert_eq!(block_on(form.submit(&api, None)), None);
        assert!(fake.keys().is_empty());
        form.name.set(" Food ".into());
        fake.reply(
            "POST /tax_categories",
            409,
            json!({ "error": { "code": "name_taken", "message": "taken", "fields": { "name": ["is already used"] } } }),
        );
        assert_eq!(block_on(form.submit(&api, None)), None);
        assert_eq!(form.errors.get_untracked()["name"], t("error.name_taken"));
        form.default.set(true);
        fake.reply("POST /tax_categories", 201, category("c2", "Food", true));
        assert!(block_on(form.submit(&api, None)).is_some());
        assert_eq!(
            fake.bodies("POST /tax_categories")[1],
            json!({ "name": "Food", "is_default": true })
        );

        let new = RateForm::new(None, &categories(), "US");
        assert_eq!(new.country.get_untracked(), "US");
        new.name.set("Sales".into());
        new.percent.set("8.255".into());
        new.country.set("USA".into());
        assert_eq!(new.call(None), None);
        let errors = new.errors.get_untracked();
        assert!(errors.contains_key("rate") && errors.contains_key("country_code"));
        new.percent.set("8.25".into());
        new.country.set("us".into());
        new.state.set("tx".into());
        fake.reply("POST /tax_rates", 201, rate());
        let created = block_on(new.submit(&api, None)).unwrap();
        assert_eq!(
            fake.bodies("POST /tax_rates"),
            [
                json!({ "name": "Sales", "rate": "0.0825", "tax_category_id": "c1",
                "country_code": "US", "state_code": "TX", "show_rate_in_label": true })
            ]
        );

        let edit = RateForm::new(Some(&created), &categories(), "");
        assert_eq!(edit.percent.get_untracked(), "8.25");
        assert_eq!(edit.category.get_untracked(), "");
        edit.category.set("c2".into());
        edit.country.set(String::new());
        let body = edit.call(Some("r1")).unwrap().body.unwrap();
        assert_eq!(
            body,
            json!({ "tax_category_id": "c2", "country_code": null, "state_code": null })
        );

        let rename = CategoryForm::new(Some(&categories()[1]));
        rename.name.set("Groceries".into());
        fake.reply(
            "PATCH /tax_categories/c2",
            200,
            category("c2", "Groceries", false),
        );
        assert!(block_on(rename.submit(&api, Some("c2"))).is_some());
        assert_eq!(
            fake.bodies("PATCH /tax_categories/c2"),
            [json!({ "name": "Groceries" })]
        );

        let href = |p: &str| format!("/admin/s1/{p}");
        let html = category_rows(categories(), &href).to_html();
        assert!(html.contains("settings/taxes?tax_category=c2"));
        let rows: Vec<TaxRate> = vec![created];
        let html = rate_rows(rows, &categories(), &href).to_html();
        assert!(html.contains("settings/taxes?tax_rate=r1") && html.contains("8.25"));

        fake.reply(
            "DELETE /tax_categories/c1",
            422,
            json!({ "error": { "code": "cannot_delete_default_tax_category", "message": "no" } }),
        );
        let err = block_on(api.request::<Value>("DELETE", "/tax_categories/c1", None)).unwrap_err();
        assert_eq!(
            tax_error(&err, "x", &[]),
            "The default tax category cannot be deleted. Make another category the default first."
        );
    });
}

#[test]
fn products_save_a_tax_category_and_show_price_refusals() {
    run(|fake, api| {
        fake.reply(
            "GET /tax_categories?limit=100",
            200,
            json!({ "data": [category("c1", "Default", true)], "meta": { "next_cursor": "c1" } }),
        );
        fake.reply(
            "GET /tax_categories?limit=100&cursor=c1",
            200,
            json!({ "data": [category("c2", "Food", false)], "meta": { "next_cursor": null } }),
        );
        assert_eq!(
            block_on(ecom_rust_admin::settings_taxes::categories(&api)),
            Ok(categories())
        );

        let mut product = json!({ "id": "p1", "name": "Mug", "slug": "mug", "description": null,
            "status": "draft", "category_ids": [], "tax_category_id": "c2", "price": null,
            "updated_at": "2026-12-29T05:56:10.000Z",
            "variants": [{ "id": "v1", "sku": null, "price": null, "stock": 0,
                "available_stock": 0, "option_value_ids": [] }] });
        let form = ProductForm::new(None, "USD".into(), vec![]);
        form.name.set("Mug".into());
        form.tax_category.set("c2".into());
        let row = form.variants.get_untracked()[0].clone();
        row.price.set("100000000000000000000".into());
        fake.reply(
            "POST /products",
            422,
            json!({ "error": { "code": "validation_error", "message": "invalid", "fields": { "price": ["money_overflow"] } } }),
        );
        assert!(block_on(form.save(&api)).is_err());
        assert_eq!(
            row.errors.get_untracked()["price"],
            t("product.price_refused")
        );
        assert_eq!(fake.bodies("POST /products")[0]["tax_category_id"], "c2");
        row.price.set(String::new());
        fake.reply("POST /products", 201, product.clone());
        block_on(form.save(&api)).unwrap();

        row.price.set("100000000000000000000".into());
        fake.reply(
            "PATCH /products/p1/variants/v1",
            422,
            json!({ "error": { "code": "invalid_price", "message": "Price is invalid" } }),
        );
        assert!(block_on(form.save(&api)).is_err());
        assert_eq!(
            row.errors.get_untracked()["price"],
            t("product.price_refused")
        );
        row.price.set(String::new());

        form.tax_category.set(String::new());
        product["tax_category_id"] = Value::Null;
        fake.reply("PATCH /products/p1", 200, product);
        block_on(form.save(&api)).unwrap();
        assert_eq!(
            fake.bodies("PATCH /products/p1"),
            [json!({ "tax_category_id": null })]
        );
    });
}
