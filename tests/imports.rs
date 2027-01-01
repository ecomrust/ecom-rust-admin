mod common;

use common::{Fake, signed_in};
use ecom_dashboard_core::StoreClient;
use ecom_rust_admin::api::Retries;
use ecom_rust_admin::locale::t;
use ecom_rust_admin::settings_imports::{
    CSV_MAX_BYTES, Import, complete_mapping, export_call, file_refusal, held_upload_key,
    mapping_body, mapping_ready, rows_path, start_export, start_import,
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

fn import(status: &str) -> Value {
    json!({
        "id": "i1", "number": "IMP-1", "kind": "products", "status": status,
        "original_filename": "catalog.csv", "rows_count": 2, "completed_rows_count": 1,
        "failed_rows_count": 1, "error_message": null,
        "schema_fields": [
            { "name": "slug", "required": false },
            { "name": "price", "required": true }
        ],
        "csv_headers": ["slug", "price", "name"],
        "sample_row": { "slug": "mug", "price": "12.00", "name": "Mug" },
        "mappings": [
            { "schema_field": "slug", "file_column": "slug" },
            { "schema_field": "price", "file_column": "price" }
        ]
    })
}

fn parse(value: Value) -> Import {
    serde_json::from_value(value).unwrap()
}

#[test]
fn csv_files_are_checked_without_parsing() {
    assert_eq!(file_refusal("catalog.csv", 12), None);
    assert_eq!(file_refusal("catalog.CSV", 12), None);
    assert_eq!(
        file_refusal("catalog.csv", 0),
        Some(t("imports.empty_file"))
    );
    assert_eq!(
        file_refusal("catalog.csv", CSV_MAX_BYTES + 1),
        Some(t("imports.too_large"))
    );
    assert_eq!(file_refusal("catalog.txt", 12), Some(t("imports.not_csv")));
}

#[test]
fn mapping_needs_required_fields_and_unique_columns() {
    let import = parse(import("mapping"));
    assert!(mapping_ready(
        &import,
        &[
            ("slug".into(), "slug".into()),
            ("price".into(), "price".into())
        ]
    ));
    assert!(!mapping_ready(
        &import,
        &[("slug".into(), "slug".into()), ("price".into(), "".into())]
    ));
    assert!(!mapping_ready(
        &import,
        &[
            ("slug".into(), "price".into()),
            ("price".into(), "price".into())
        ]
    ));
    assert_eq!(
        mapping_body(&[("price".into(), "price".into()), ("slug".into(), "".into())]),
        json!({
            "mappings": [
                { "schema_field": "price", "file_column": "price" },
                { "schema_field": "slug", "file_column": null }
            ]
        })
    );
}

#[test]
fn product_csv_uploads_then_opens_mapping() {
    run(|fake, api| {
        fake.reply(
            "POST /imports/upload",
            201,
            json!({ "id": "f1", "file_id": "f1", "filename": "catalog.csv",
                "content_type": "text/csv", "byte_size": 12 }),
        );
        fake.reply("POST /imports", 201, import("mapping"));
        let retries = Retries::new();
        let (opened, file) = block_on(start_import(
            &api,
            retries,
            "products",
            "catalog.csv",
            "text/csv",
            b"slug,price\n",
            None,
            "upload-key",
        ))
        .unwrap();
        assert_eq!(file, "f1");
        assert_eq!(opened.status, "mapping");
        assert_eq!(fake.keys(), ["POST /imports/upload", "POST /imports"]);
        assert_eq!(
            fake.bodies("POST /imports")[0],
            json!({ "kind": "products", "file_id": "f1" })
        );

        fake.drop_next("POST /imports");
        fake.reply("POST /imports", 201, import("mapping"));
        assert!(
            block_on(start_import(
                &api,
                retries,
                "products",
                "",
                "",
                b"",
                Some("f1".into()),
                "upload-key",
            ))
            .is_err()
        );
        let again = block_on(start_import(
            &api,
            retries,
            "products",
            "",
            "",
            b"",
            Some("f1".into()),
            "upload-key",
        ))
        .unwrap();
        assert_eq!(again.0.id, "i1");
        let bodies = fake.bodies("POST /imports");
        assert_eq!(bodies[1], bodies[2]);
        let calls = fake.calls.borrow();
        let posts: Vec<_> = calls
            .iter()
            .filter(|call| call.url.ends_with("/imports") && call.method == "POST")
            .collect();
        assert_eq!(
            posts[1].header("Idempotency-Key"),
            posts[2].header("Idempotency-Key")
        );
        drop(calls);

        fake.reply(
            "POST /imports/upload",
            201,
            json!({ "id": "f2", "file_id": "f2", "filename": "next.csv",
                "content_type": "text/csv", "byte_size": 12 }),
        );
        fake.reply("POST /imports", 201, import("mapping"));
        let replaced = block_on(start_import(
            &api,
            retries,
            "products",
            "next.csv",
            "text/csv",
            b"slug,price\n",
            Some("f1".into()),
            "next-key",
        ))
        .unwrap();
        assert_eq!(replaced.1, "f2");
        assert_eq!(
            fake.keys()
                .iter()
                .rev()
                .take(2)
                .cloned()
                .collect::<Vec<_>>(),
            ["POST /imports", "POST /imports/upload"]
        );
        assert_eq!(
            fake.bodies("POST /imports").last().unwrap(),
            &json!({ "kind": "products", "file_id": "f2" })
        );

        fake.drop_next("POST /imports/upload");
        fake.reply(
            "POST /imports/upload",
            201,
            json!({ "id": "f3", "file_id": "f3", "filename": "retry.csv",
                "content_type": "text/csv", "byte_size": 12 }),
        );
        fake.reply("POST /imports", 201, import("mapping"));
        assert!(
            block_on(start_import(
                &api,
                retries,
                "products",
                "retry.csv",
                "text/csv",
                b"slug,price\n",
                None,
                "held-upload",
            ))
            .is_err()
        );
        let replayed = block_on(start_import(
            &api,
            retries,
            "products",
            "retry.csv",
            "text/csv",
            b"slug,price\n",
            None,
            "held-upload",
        ))
        .unwrap();
        assert_eq!(replayed.1, "f3");
        let calls = fake.calls.borrow();
        let uploads: Vec<_> = calls
            .iter()
            .filter(|call| call.url.ends_with("/imports/upload"))
            .collect();
        assert_eq!(
            uploads[uploads.len() - 2].header("Idempotency-Key"),
            Some("held-upload")
        );
        assert_eq!(
            uploads[uploads.len() - 1].header("Idempotency-Key"),
            Some("held-upload")
        );
        assert_eq!(
            uploads[uploads.len() - 2].body,
            uploads[uploads.len() - 1].body
        );
    });
}

#[test]
fn same_csv_keeps_its_upload_key_until_the_file_changes() {
    let mut held = None;
    let first = held_upload_key(&mut held, "catalog.csv", b"slug,price\n");
    assert_eq!(
        held_upload_key(&mut held, "catalog.csv", b"slug,price\n"),
        first
    );
    assert_ne!(
        held_upload_key(&mut held, "next.csv", b"slug,price\n"),
        first
    );
    let replaced = held_upload_key(&mut held, "next.csv", b"slug,name\n");
    assert_ne!(replaced, first);
    assert_eq!(
        held_upload_key(&mut held, "next.csv", b"slug,name\n"),
        replaced
    );
}

#[test]
fn failed_row_errors_name_the_field() {
    assert_eq!(
        ecom_rust_admin::settings_imports::row_error(Some(&json!({
            "code": "validation_error",
            "field": "email",
            "message": "is invalid"
        }))),
        "email is invalid"
    );
}

#[test]
fn start_import_sends_the_chosen_mapping() {
    run(|fake, api| {
        fake.reply(
            "POST /imports/i1/complete_mapping",
            200,
            import("completed_mapping"),
        );
        let started = block_on(complete_mapping(
            &api,
            Retries::new(),
            "i1",
            &[
                ("slug".into(), "slug".into()),
                ("price".into(), "price".into()),
            ],
        ))
        .unwrap();
        assert_eq!(started.status, "completed_mapping");
        assert_eq!(
            fake.bodies("POST /imports/i1/complete_mapping")[0],
            mapping_body(&[
                ("slug".into(), "slug".into()),
                ("price".into(), "price".into())
            ])
        );
    });
}

#[test]
fn export_uses_the_current_list_filter() {
    assert_eq!(
        export_call("customers", "  ann ").body.unwrap(),
        json!({
            "kind": "customers",
            "filters": [{ "field": "search", "op": "contains", "value": "ann" }]
        })
    );
    assert_eq!(
        export_call("products", "").body.unwrap(),
        json!({ "kind": "products", "filters": [] })
    );
    assert_eq!(
        rows_path("i1", true, Some("25")),
        "/imports/i1/rows?limit=25&filter[status][eq]=failed&cursor=25"
    );

    run(|fake, api| {
        fake.reply(
            "POST /exports",
            201,
            json!({
                "id": "e1", "number": "EXP-1", "kind": "products", "status": "pending",
                "filename": null, "error_message": null
            }),
        );
        let export = block_on(start_export(&api, Retries::new(), "products", "mug")).unwrap();
        assert_eq!(export.status, "pending");
        assert_eq!(
            fake.bodies("POST /exports")[0],
            json!({
                "kind": "products",
                "filters": [{ "field": "search", "op": "contains", "value": "mug" }]
            })
        );
    });
}
