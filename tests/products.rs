mod common;

use common::{Fake, signed_in};
use ecom_rust_admin::api::{Category, Context, OptionType, Product, products, products_path};
use ecom_rust_admin::catalog::{CategoryForm, OptionForm};
use ecom_rust_admin::locale::{items, t};
use ecom_rust_admin::product_form::{
    ProductForm, combination_count, combinations, is_price, needs_confirmation,
};
use ecom_rust_admin::products::product_rows;
use ecom_rust_admin::ui::EmptyState;
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::{Value, json};

fn product(price: Option<&str>) -> Value {
    let price = price.map(|amount| json!({ "amount": amount, "currency": "USD" }));
    json!({
        "id": "p1", "name": "Mug", "slug": "mug", "description": null, "status": "draft",
        "default_variant_id": "v1", "category_ids": [], "purchasable": true, "price": price,
        "created_at": "2026-12-29T05:56:10.000Z", "updated_at": "2026-12-29T05:56:10.000Z",
        "thumbnail_url": null,
        "media": [{ "id": "m1", "product_id": "p1", "file_id": "f1", "alt": "Front", "position": 0, "original_url": "/files/public/a" }],
        "variants": [variant("v1", price.clone(), &[])]
    })
}

fn variant(id: &str, price: Option<Value>, options: &[&str]) -> Value {
    json!({ "id": id, "sku": "MUG", "price": price, "stock": 3, "available_stock": 3,
        "in_stock": true, "purchasable": true, "option_value_ids": options })
}

fn size() -> OptionType {
    serde_json::from_value(
        json!({ "id": "size", "name": "size", "label": "Size", "values": [
        { "id": "s", "name": "s", "label": "S" }, { "id": "l", "name": "l", "label": "L" }
    ] }),
    )
    .unwrap()
}

fn form(value: Value) -> ProductForm {
    ProductForm::new(
        Some(serde_json::from_value(value).unwrap()),
        "USD".into(),
        vec![size()],
    )
}

fn row(form: ProductForm, i: usize) -> ecom_rust_admin::product_form::VariantForm {
    form.variants.get_untracked()[i].clone()
}

fn run(body: impl FnOnce(&Fake, ecom_dashboard_core::StoreClient)) {
    Owner::new().with(|| {
        let (fake, client) = signed_in();
        body(&fake, client.store("s1"));
    });
}

#[test]
fn empty_lists_use_the_contract_copy() {
    let html = Owner::new().with(|| {
        view! { <EmptyState heading=t("products.empty") body=t("products.empty_body")><span>"x"</span></EmptyState> }.to_html()
    });
    assert!(html.contains("No products yet"));
    assert!(
        html.contains("Create a product with a variant, price, and stock so shoppers can buy it.")
    );
    assert_eq!(
        t("categories.empty_body"),
        "Create a category so staff can organize the catalog."
    );
    assert_eq!(items(1), "1 item");
    assert_eq!(items(3), "3 items");
}

#[test]
fn product_search_and_rows_keep_decimal_prices() {
    run(|fake, api| {
        assert_eq!(products_path("  "), "/products");
        let path = "/products?filter[search][contains]=red%20%26%20mug";
        assert_eq!(products_path("red & mug"), path);
        fake.reply(
            &format!("GET {path}"),
            200,
            json!({ "data": [product(Some("1234.50")), product(None)] }),
        );
        let rows: Vec<Product> = block_on(products(&api, "red & mug")).unwrap();
        let context = Context {
            default_currency: "USD".into(),
            timezone: "UTC".into(),
        };
        let html = product_rows(rows, &|p| format!("/admin/s1/{p}"), &context).to_html();
        assert!(html.contains("USD 1,234.50"));
        assert!(html.contains("Unavailable"));
        assert!(html.contains(r#"href="/admin/s1/products/p1""#));
    });
}

#[test]
fn activation_needs_a_base_price() {
    assert_eq!(
        t("product.activate_help"),
        "Shoppers see a product only after it is active, published to the shop channel, and at least one live variant has a base price."
    );
    run(|fake, api| {
        let form = form(product(None));
        assert!(!form.can_activate());
        row(form, 0).price.set("12.5x".into());
        assert!(!form.can_activate());
        assert!(!is_price("1."));
        row(form, 0).price.set("12.50".into());
        assert!(form.can_activate());

        let priced = json!({ "amount": "12.5", "currency": "USD" });
        fake.reply(
            "PATCH /products/p1/variants/v1",
            200,
            variant("v1", Some(priced), &[]),
        );
        let mut active = product(Some("12.5"));
        active["status"] = json!("active");
        fake.reply("POST /products/p1/activate", 200, active);
        block_on(form.transition(&api, "activate")).unwrap();
        assert_eq!(
            fake.keys(),
            [
                "PATCH /products/p1/variants/v1",
                "POST /products/p1/activate"
            ]
        );
        assert_eq!(
            fake.bodies("PATCH /products/p1/variants/v1")[0],
            json!({ "price": { "amount": "12.50", "currency": "USD" } })
        );
        assert_eq!(form.status(), "active");
    });
}

#[test]
fn create_sends_the_first_variant_and_keeps_what_landed() {
    run(|fake, api| {
        let form = ProductForm::new(None, "USD".into(), vec![size()]);
        assert_eq!(block_on(form.save(&api)), Err(None));
        assert!(form.errors.get_untracked().contains_key("name"));

        form.name.set(" Mug ".into());
        form.description.set("Plain text".into());
        form.category_ids.set(vec!["c1".into()]);
        row(form, 0).sku.set("MUG".into());
        row(form, 0).price.set("9.99".into());
        row(form, 0).stock.set("3".into());
        form.offer("size", true);
        form.generate(&[("size".into(), vec!["s".into(), "l".into()])]);
        assert_eq!(form.variants.get_untracked().len(), 2);

        let priced = json!({ "amount": "9.99", "currency": "USD" });
        let mut created = product(Some("9.99"));
        created["description"] = json!("Plain text");
        created["category_ids"] = json!(["c1"]);
        fake.reply("POST /products", 201, created);
        fake.reply(
            "PATCH /products/p1/variants/v1",
            200,
            variant("v1", Some(priced.clone()), &["s"]),
        );
        fake.reply(
            "POST /products/p1/variants",
            409,
            json!({ "error": { "code": "sku_taken", "message": "taken", "fields": { "sku": ["is already used"] } } }),
        );
        assert!(block_on(form.save(&api)).unwrap_err().is_some());
        assert_eq!(
            fake.bodies("POST /products")[0],
            json!({ "name": "Mug", "slug": null, "description": "Plain text", "category_ids": ["c1"],
                "sku": "MUG", "price": priced, "stock": 3 })
        );
        assert_eq!(
            fake.bodies("PATCH /products/p1/variants/v1")[0],
            json!({ "options": [{ "option_type_id": "size", "option_value_id": "s" }] })
        );
        assert_eq!(
            row(form, 1).errors.get_untracked()["sku"],
            "is already used"
        );

        fake.calls.borrow_mut().clear();
        fake.reply(
            "POST /products/p1/variants",
            201,
            variant("v2", Some(priced.clone()), &["l"]),
        );
        assert_eq!(block_on(form.save(&api)).unwrap(), "p1");
        assert_eq!(fake.keys(), ["POST /products/p1/variants"]);
        assert_eq!(
            fake.bodies("POST /products/p1/variants")[0],
            json!({ "price": priced, "stock": 3, "options": [{ "option_type_id": "size", "option_value_id": "l" }] })
        );
    });
}

#[test]
fn edits_patch_only_changes_and_bind_field_errors() {
    run(|fake, api| {
        let form = form(product(Some("10")));
        block_on(form.save(&api)).unwrap();
        assert!(fake.keys().is_empty());

        row(form, 0).price.set(String::new());
        row(form, 0).stock.set("-1".into());
        assert_eq!(block_on(form.save(&api)), Err(None));
        let errors = row(form, 0).errors.get_untracked();
        assert!(errors.contains_key("price") && errors.contains_key("stock"));
        row(form, 0).price.set("10".into());
        row(form, 0).stock.set("5".into());

        form.slug.set("taken".into());
        fake.reply(
            "PATCH /products/p1",
            409,
            json!({ "error": { "code": "slug_taken", "message": "taken", "fields": { "slug": ["is already used"] } } }),
        );
        assert!(block_on(form.save(&api)).is_err());
        assert_eq!(form.errors.get_untracked()["slug"], "is already used");
        form.slug.set("mug".into());

        form.media.get_untracked()[0].alt.set(String::new());
        fake.reply(
            "PATCH /products/p1/variants/v1",
            200,
            variant("v1", None, &[]),
        );
        fake.reply("PATCH /products/p1/media/m1", 200, json!({ "id": "m1" }));
        block_on(form.save(&api)).unwrap();
        assert_eq!(
            fake.bodies("PATCH /products/p1/variants/v1")[0],
            json!({ "stock": 5 })
        );
        assert_eq!(
            fake.bodies("PATCH /products/p1/media/m1")[0],
            json!({ "alt": null })
        );

        let extra = form.add_variant();
        form.remove_variant(0);
        fake.calls.borrow_mut().clear();
        fake.reply("POST /products/p1/variants", 201, variant("v3", None, &[]));
        fake.reply("DELETE /products/p1/variants/v1", 204, Value::Null);
        block_on(form.save(&api)).unwrap();
        assert_eq!(
            fake.keys(),
            [
                "POST /products/p1/variants",
                "DELETE /products/p1/variants/v1"
            ]
        );
        assert_eq!(extra.saved.get_untracked().unwrap().id, "v3");
    });
}

#[test]
fn image_upload_attaches_the_file() {
    run(|fake, api| {
        let form = form(product(None));
        fake.reply(
            "POST /files",
            201,
            json!({ "id": "f2", "filename": "a.png" }),
        );
        fake.reply(
            "POST /products/p1/media",
            201,
            json!({ "id": "m2", "alt": "Mug", "original_url": "/files/public/b" }),
        );
        block_on(form.upload(&api, "a.png", "image/png", b"png", "")).unwrap();
        assert_eq!(
            fake.bodies("POST /products/p1/media")[0],
            json!({ "file_id": "f2", "alt": "Mug" })
        );
        assert_eq!(fake.calls.borrow()[0].header("Idempotency-Key"), None);
        assert_eq!(form.media.get_untracked().len(), 2);
    });
}

#[test]
fn large_option_matrices_ask_first() {
    let values = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
    let ten = vec![("a".to_string(), values(25)), ("b".to_string(), values(10))];
    assert_eq!(combination_count(&ten), 250);
    assert!(!needs_confirmation(combination_count(&ten)));
    let big = vec![("a".to_string(), values(26)), ("b".to_string(), values(10))];
    assert!(needs_confirmation(combination_count(&big)));
    assert_eq!(combinations(&ten).len(), 250);
    assert!(combinations(&[("a".into(), vec![])]).is_empty());

    run(|_, _| {
        let form = form(product(Some("5")));
        let selection = [("size".to_string(), vec!["s".to_string(), "l".to_string()])];
        form.offer("size", true);
        form.generate(&selection);
        form.generate(&selection);
        assert_eq!(form.variants.get_untracked().len(), 2);
        assert_eq!(row(form, 1).price.get_untracked(), "5");
    });
}

#[test]
fn categories_and_option_types_map_to_requests() {
    run(|fake, api| {
        let category = CategoryForm::default();
        category.name.set("Cups".into());
        category.parent.set("c1".into());
        let made = Category {
            id: "c2".into(),
            name: "Cups".into(),
            parent_id: Some("c1".into()),
        };
        fake.reply("POST /categories", 201, json!({ "id": made.id, "name": made.name, "parent_id": made.parent_id, "permalink": "cups" }));
        assert!(block_on(category.submit(&api)));
        assert_eq!(
            fake.bodies("POST /categories")[0],
            json!({ "name": "Cups", "parent_id": "c1" })
        );

        let options = OptionForm::new();
        options.open(None);
        options.label.set("Color".into());
        options.values.get_untracked()[0].label.set("Red".into());
        options.add_value();
        assert_eq!(
            options.call().unwrap().body.unwrap(),
            json!({ "label": "Color", "values": ["Red"] })
        );

        options.open(Some(&size()));
        let rows = options.values.get_untracked();
        rows[0].label.set("Small".into());
        options.remove_value(rows[1].key);
        options.add_value();
        options.values.get_untracked()[1].label.set("XL".into());
        fake.reply(
            "PATCH /option_types/size",
            422,
            json!({ "error": { "code": "option_value_in_use", "message": "a live variant uses this option value" } }),
        );
        assert!(!block_on(options.submit(&api)));
        assert_eq!(
            fake.bodies("PATCH /option_types/size")[0],
            json!({ "label": "Size", "option_values": [{ "id": "s", "label": "Small" }, { "id": null, "label": "XL" }] })
        );
        assert_eq!(
            options.errors.get_untracked()["values"],
            "a live variant uses this option value"
        );
        assert!(options.editing.get_untracked().is_some());
    });
}

#[test]
fn every_copy_key_exists() {
    for file in std::fs::read_dir("src").unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "rs") {
            let source = std::fs::read_to_string(path).unwrap();
            for part in source.split("t(\"").skip(1) {
                let key = part.split('"').next().unwrap();
                if key.contains('.') {
                    let key: &'static str = Box::leak(key.to_owned().into_boxed_str());
                    assert_ne!(t(key), key);
                }
            }
        }
    }
}

fn option(id: &str, values: &[&str]) -> OptionType {
    let values: Vec<_> = values
        .iter()
        .map(|v| json!({ "id": v, "label": v }))
        .collect();
    serde_json::from_value(json!({ "id": id, "label": id, "values": values })).unwrap()
}

#[test]
fn generating_variants_never_changes_existing_values() {
    run(|_, _| {
        let types = vec![
            option("size", &["s", "m", "l"]),
            option("color", &["blue", "black"]),
        ];
        let mut saved = product(Some("5"));
        saved["variants"] = json!([
            variant("v1", None, &["s"]),
            variant("v2", None, &["m"]),
            variant("v3", None, &["l"]),
        ]);
        let form = ProductForm::new(
            Some(serde_json::from_value(saved).unwrap()),
            "USD".into(),
            types,
        );
        form.offer("color", true);
        let pick = |k: &str, vs: &[&str]| {
            (
                k.to_string(),
                vs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
            )
        };
        form.generate(&[pick("size", &["s", "m"]), pick("color", &["blue", "black"])]);
        let rows = form.variants.get_untracked();
        let pairs: Vec<(String, String)> = rows
            .iter()
            .map(|r| {
                let p = r.picks.get_untracked();
                (
                    p.get("size").cloned().unwrap_or_default(),
                    p.get("color").cloned().unwrap_or_default(),
                )
            })
            .collect();
        let want = [
            ("s", "blue"),
            ("m", "blue"),
            ("l", ""),
            ("s", "black"),
            ("m", "black"),
        ];
        assert_eq!(pairs, want.map(|(a, b)| (a.to_string(), b.to_string())));

        // Generating on one option type leaves the other type's value in place.
        form.generate(&[pick("color", &["green"])]);
        assert_eq!(row(form, 0).picks.get_untracked()["color"], "blue");
        assert_eq!(row(form, 2).picks.get_untracked()["size"], "l");
        assert_eq!(row(form, 2).picks.get_untracked()["color"], "green");
    });
}

#[test]
fn an_older_search_cannot_replace_a_newer_one() {
    run(|_, _| {
        let load = ecom_rust_admin::ui::Load::<&str>::idle();
        let older = load.start(async { Ok("linen") });
        let newer = load.start(async { Ok("canvas") });
        block_on(newer);
        block_on(older);
        assert_eq!(load.state.get_untracked(), Some(Ok("canvas")));
    });
}

#[test]
fn a_started_save_finishes_after_the_page_closes() {
    let (fake, client) = common::signed_in();
    let api = client.store("s1");
    let owner = Owner::new();
    let mut saved = product(Some("5"));
    saved["variants"] = json!([variant("v1", None, &[]), variant("v2", None, &[])]);
    let form = owner.with(|| {
        let form = form(saved.clone());
        form.name.set("Cup".into());
        row(form, 0).stock.set("7".into());
        row(form, 1).stock.set("8".into());
        form.media.get_untracked()[0].alt.set("Back".into());
        form
    });
    fake.reply("PATCH /products/p1", 200, saved);
    fake.reply(
        "PATCH /products/p1/variants/v1",
        200,
        variant("v1", None, &[]),
    );
    fake.reply(
        "PATCH /products/p1/variants/v2",
        200,
        variant("v2", None, &[]),
    );
    fake.reply("PATCH /products/p1/media/m1", 200, json!({}));
    fake.reply("POST /products/p1/activate", 200, product(Some("5")));
    let held = fake.hold();
    let mut pending = Box::pin(form.transition(&api, "activate"));
    common::start(pending.as_mut());
    owner.cleanup();
    held.set(false);
    block_on(pending).unwrap();
    assert_eq!(
        fake.keys(),
        [
            "PATCH /products/p1",
            "PATCH /products/p1/variants/v1",
            "PATCH /products/p1/variants/v2",
            "PATCH /products/p1/media/m1",
            "POST /products/p1/activate"
        ]
    );
    assert_eq!(
        fake.bodies("PATCH /products/p1/variants/v2")[0],
        json!({ "stock": 8 })
    );
}

#[test]
fn creating_a_product_finishes_its_variants_after_the_page_closes() {
    let (fake, client) = signed_in();
    let api = client.store("s1");
    let owner = Owner::new();
    let form = owner.with(|| {
        let form = ProductForm::new(None, "USD".into(), vec![size()]);
        form.name.set("Mug".into());
        form.offer("size", true);
        form.generate(&[("size".into(), vec!["s".into(), "l".into()])]);
        form
    });
    fake.reply("POST /products", 201, product(None));
    fake.reply(
        "PATCH /products/p1/variants/v1",
        200,
        variant("v1", None, &["s"]),
    );
    fake.reply(
        "POST /products/p1/variants",
        201,
        variant("v2", None, &["l"]),
    );
    let held = fake.hold();
    let mut pending = Box::pin(form.save(&api));
    common::start(pending.as_mut());
    owner.cleanup();
    held.set(false);
    assert_eq!(block_on(pending).unwrap(), "p1");
    assert_eq!(fake.keys().len(), 3);
}

#[test]
fn removed_variants_free_their_sku_first() {
    run(|fake, api| {
        let mut saved = product(None);
        saved["variants"] = json!([variant("v1", None, &[]), variant("v2", None, &[])]);
        let form = form(saved);
        form.remove_variant(1);
        form.add_variant().sku.set("MUG".into());
        fake.reply("DELETE /products/p1/variants/v2", 204, Value::Null);
        fake.reply("POST /products/p1/variants", 201, variant("v3", None, &[]));
        block_on(form.save(&api)).unwrap();
        assert_eq!(
            fake.keys(),
            [
                "DELETE /products/p1/variants/v2",
                "POST /products/p1/variants"
            ]
        );
    });
}

#[test]
fn blank_slugs_and_write_failures_are_reported() {
    run(|fake, api| {
        let form = form(product(None));
        form.slug.set(" ".into());
        assert_eq!(block_on(form.save(&api)), Err(None));
        assert_eq!(form.errors.get_untracked()["slug"], "Enter a slug.");
        assert!(fake.keys().is_empty());
        let offline = ecom_dashboard_core::ClientError::Network("down".into());
        assert_eq!(
            ecom_rust_admin::ui::write_error(&offline, "banner", &[]),
            "Could not save this change. Check your connection and try again."
        );
    });
}

#[test]
fn a_late_option_save_leaves_a_newly_opened_form_alone() {
    run(|fake, api| {
        let options = OptionForm::new();
        options.open(Some(&size()));
        fake.reply(
            "PATCH /option_types/size",
            200,
            json!({ "id": "size", "label": "Size", "values": [] }),
        );
        let held = fake.hold();
        let mut pending = Box::pin(options.submit(&api));
        common::start(pending.as_mut());
        options.open(None);
        held.set(false);
        assert!(block_on(pending));
        assert_eq!(options.editing.get_untracked(), Some(None));
    });
}
