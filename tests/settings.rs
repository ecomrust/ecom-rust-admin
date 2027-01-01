use ecom_dashboard_core::Permissions;
use ecom_rust_admin::settings::visible;

fn perms(keys: &[&str]) -> Permissions {
    Permissions::new(keys.iter().map(|k| k.to_string()))
}

#[test]
fn settings_index_groups_and_hides_unreadable_entries() {
    let all = visible(&perms(&[
        "read_settings",
        "read_delivery_methods",
        "read_stock",
        "read_webhooks",
        "write_products",
    ]));
    assert_eq!(
        all.iter().map(|(group, _)| *group).collect::<Vec<_>>(),
        ["Store", "Selling", "Shipping", "Developer"]
    );
    assert_eq!(all[0].1, [("settings/store", "Store")]);
    assert_eq!(
        all[1].1.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        ["Payments", "Taxes"]
    );
    assert_eq!(
        all[2].1.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        ["Delivery", "Stock locations"]
    );
    assert_eq!(
        all[3].1.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
        ["Webhooks", "Imports and exports"]
    );

    let stock = visible(&perms(&["read_stock"]));
    assert_eq!(stock.len(), 1);
    assert_eq!(stock[0].0, "Shipping");
    assert_eq!(
        stock[0].1,
        [("settings/stock-locations", "Stock locations")]
    );

    let delivery = visible(&perms(&["read_delivery_methods"]));
    assert_eq!(delivery[0].1, [("settings/delivery", "Delivery")]);

    let none = visible(&perms(&["read_orders"]));
    assert!(none.is_empty());
}
