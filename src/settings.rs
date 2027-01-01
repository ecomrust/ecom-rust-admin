//! The settings index, grouped as Store, Selling, Shipping, and Developer.

use ecom_dashboard_core::{Permissions, Route, RouteCtx};
use leptos::prelude::*;

use crate::locale::t;
use crate::products::tenant;
use crate::ui::{Card, EmptyState, Header};

/// Settings pages the caller may open, grouped in index order.
pub fn visible(
    permissions: &Permissions,
) -> Vec<(&'static str, Vec<(&'static str, &'static str)>)> {
    [
        (
            t("settings.store"),
            vec![(
                Route::StoreSettings,
                crate::settings_store::PAGE,
                t("settings.store_entry"),
            )],
        ),
        (
            t("settings.selling"),
            vec![
                (
                    Route::PaymentMethods,
                    crate::settings_payments::PAGE,
                    t("settings.payments"),
                ),
                (Route::Taxes, crate::settings_taxes::PAGE, t("taxes.title")),
            ],
        ),
        (
            t("settings.shipping"),
            vec![
                (
                    Route::Delivery,
                    crate::settings_delivery::PAGE,
                    t("delivery.title"),
                ),
                (
                    Route::StockLocations,
                    crate::settings_locations::PAGE,
                    t("locations.title"),
                ),
            ],
        ),
        (
            t("settings.developer"),
            vec![
                (
                    Route::Webhooks,
                    crate::settings_webhooks::PAGE,
                    t("webhooks.title"),
                ),
                (
                    Route::Imports,
                    crate::settings_imports::PAGE,
                    t("imports.title"),
                ),
                (
                    Route::Plugins,
                    crate::settings_plugins::PAGE,
                    t("plugins.title"),
                ),
            ],
        ),
    ]
    .into_iter()
    .filter_map(|(group, entries)| {
        let links: Vec<_> = entries
            .into_iter()
            .filter(|(route, ..)| route.allowed(permissions))
            .map(|(_, path, label)| (path, label))
            .collect();
        (!links.is_empty()).then_some((group, links))
    })
    .collect()
}

pub fn settings_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let groups: Vec<_> = visible(&tenant.permissions)
        .into_iter()
        .map(|(group, entries)| {
            let links = entries
                .into_iter()
                .map(|(path, label)| {
                    let href = tenant.href(path);
                    view! { <li><a href=href>{label}</a></li> }
                })
                .collect_view();
            view! {
                <Card title=group>
                    <ul class="store-list">{links}</ul>
                </Card>
            }
        })
        .collect();
    view! {
        <div class="stack page">
            <Header title=t("settings.title")/>
            {if groups.is_empty() {
                view! { <EmptyState heading=t("settings.empty") body=t("settings.empty_body")/> }.into_any()
            } else {
                groups.into_any()
            }}
        </div>
    }
}
