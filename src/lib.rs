pub mod api;
pub mod auth;
pub mod b2b;
pub mod catalog;
pub mod companies;
pub mod customers;
pub mod editor;
pub mod groups;
pub mod inventory;
pub mod locale;
pub mod loyalty;
pub mod orders;
pub mod plugin_ui;
pub mod product_form;
pub mod products;
pub mod promotions;
pub mod settings;
pub mod settings_delivery;
pub mod settings_imports;
pub mod settings_locations;
pub mod settings_payments;
pub mod settings_plugins;
pub mod settings_store;
pub mod settings_taxes;
pub mod settings_webhooks;
pub mod transfers;
pub mod ui;

use ecom_dashboard_core::{AdminClient, Dashboard, DashboardBuilder, Route};

pub fn dashboard() -> DashboardBuilder {
    let client = AdminClient::browser();
    Dashboard::builder()
        .client(client.clone())
        .plugin_nav({
            let client = client.clone();
            move || plugin_ui::shell_plugin_nav(&client)
        })
        .page(Route::Setup, auth::setup_page)
        .page(Route::Login, auth::login_page)
        .page(Route::StorePicker, auth::store_picker)
        .page(Route::Products, products::products_page)
        .page(Route::NewProduct, editor::editor_page)
        .page(Route::Product, editor::editor_page)
        .page(Route::Categories, catalog::categories_page)
        .page(Route::Options, catalog::options_page)
        .page(Route::Catalogs, b2b::catalogs_page)
        .page(Route::Catalog, b2b::catalog_page)
        .page(Route::PriceLists, b2b::price_lists_page)
        .page(Route::PriceList, b2b::price_list_page)
        .page(Route::Orders, orders::orders_page)
        .page(Route::Order, orders::order_page)
        .page(Route::Inventory, inventory::inventory_page)
        .page(Route::Transfers, transfers::transfers_page)
        .page(Route::Transfer, transfers::transfer_page)
        .page(Route::Customers, customers::customers_page)
        .page(Route::Customer, customers::customer_page)
        .page(Route::CustomerGroups, groups::groups_page)
        .page(Route::CustomerGroup, groups::group_page)
        .page(Route::Companies, companies::companies_page)
        .page(Route::Company, companies::company_page)
        .page(Route::GiftCards, loyalty::gift_cards_page)
        .page(Route::StoreCredits, loyalty::store_credits_page)
        .page(Route::Promotions, promotions::promotions_page)
        .page(Route::Promotion, promotions::promotion_page)
        .page(Route::Settings, settings::settings_page)
        .page(Route::StoreSettings, settings_store::store_page)
        .page(Route::PaymentMethods, settings_payments::payments_page)
        .page(Route::Taxes, settings_taxes::taxes_page)
        .page(Route::Delivery, settings_delivery::delivery_page)
        .page(Route::DeliveryMethod, settings_delivery::method_page)
        .page(Route::StockLocations, settings_locations::locations_page)
        .page(Route::Webhooks, settings_webhooks::webhooks_page)
        .page(Route::Webhook, settings_webhooks::webhook_page)
        .page(Route::Imports, settings_imports::imports_page)
        .page(Route::Plugins, settings_plugins::plugins_page)
        .page(Route::Plugin, settings_plugins::plugin_page)
        .page(Route::PluginPage, plugin_ui::plugin_page)
}

pub fn mount() {
    dashboard().mount();
}
