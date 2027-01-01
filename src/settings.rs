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
    let ui = crate::products::load_with(tenant.api.clone(), |api| async move {
        Ok(crate::plugin_ui::contributions_or_empty(
            crate::plugin_ui::load(&api).await,
        ))
    });
    let permissions = tenant.permissions.clone();
    #[cfg(target_arch = "wasm32")]
    {
        let refresh = ui;
        window_event_listener(leptos::ev::focus, move |_| refresh.reload());
        set_interval(move || ui.reload(), std::time::Duration::from_secs(5 * 60));
    }
    view! {
        <div class="stack page">
            <Header title=t("settings.title")/>
            {ui.view_as(None, t("settings.loading"), t("settings.error"), move |loaded: crate::plugin_ui::PluginUi| {
                settings_groups(&permissions, &tenant, loaded)
            })}
        </div>
    }
}

/// Settings groups with plugin entries kept as owned strings for this render.
pub fn settings_groups(
    permissions: &ecom_dashboard_core::Permissions,
    tenant: &ecom_dashboard_core::TenantCtx,
    ui: crate::plugin_ui::PluginUi,
) -> AnyView {
    let mut groups: Vec<(String, Vec<(String, String)>)> = visible(permissions)
        .into_iter()
        .map(|(group, links)| {
            (
                group.to_owned(),
                links
                    .into_iter()
                    .map(|(path, label)| (path.to_owned(), label.to_owned()))
                    .collect(),
            )
        })
        .collect();
    for entry in crate::plugin_ui::settings_entries(&ui) {
        if let Some((_, links)) = groups.iter_mut().find(|(group, _)| *group == entry.group) {
            if !links.iter().any(|(_, label)| *label == entry.label) {
                links.push((entry.path, entry.label));
            }
        } else {
            groups.push((entry.group, vec![(entry.path, entry.label)]));
        }
    }
    if groups.is_empty() {
        return view! { <EmptyState heading=t("settings.empty") body=t("settings.empty_body")/> }
            .into_any();
    }
    groups
        .into_iter()
        .map(|(group, entries)| {
            let links = entries
                .into_iter()
                .map(|(path, label)| {
                    let href = tenant.href(&path);
                    view! { <li><a href=href>{label}</a></li> }
                })
                .collect_view();
            view! {
                <Card title=group>
                    <ul class="store-list">{links}</ul>
                </Card>
            }
        })
        .collect_view()
        .into_any()
}
