use ecom_rust_admin::b2b::{Catalog, PriceList, assignment_body};
use serde_json::json;

#[test]
fn assignment_names_one_audience() {
    assert_eq!(
        assignment_body("company", "co1"),
        Some(json!({ "audience_type": "company", "audience_id": "co1" }))
    );
    assert_eq!(
        assignment_body("customer_group", "g1"),
        Some(json!({ "audience_type": "customer_group", "audience_id": "g1" }))
    );
    assert_eq!(assignment_body("company", " "), None);
    assert_eq!(assignment_body("both", "co1"), None);
}

#[test]
fn catalog_and_price_list_json_keep_owner_and_breaks() {
    let catalog: Catalog = serde_json::from_value(json!({
        "id": "cat1",
        "name": "Trade",
        "description": null,
        "status": "inactive",
        "minimum_order_quantity": 6,
        "order_multiple": null,
        "products_count": 1,
        "price_list_id": "pl1",
        "assignments": [{
            "id": "a1",
            "audience_type": "company",
            "customer_group_id": null,
            "company_id": "co1"
        }]
    }))
    .unwrap();
    assert_eq!(catalog.price_list_id.as_deref(), Some("pl1"));
    assert_eq!(catalog.assignments[0].company_id.as_deref(), Some("co1"));

    let list: PriceList = serde_json::from_value(json!({
        "id": "pl1",
        "name": "Trade",
        "description": null,
        "status": "inactive",
        "catalog_id": "cat1",
        "standalone": false
    }))
    .unwrap();
    assert_eq!(list.catalog_id.as_deref(), Some("cat1"));
    assert!(!list.standalone);
}
