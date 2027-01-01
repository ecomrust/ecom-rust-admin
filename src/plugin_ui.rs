//! Declarative plugin contributions and the sandboxed screen host.

use std::cell::RefCell;
use std::collections::BTreeMap;

use ecom_dashboard_core::{AdminClient, ClientError, PluginNavChild, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, TextField, format_money};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::locale::t;
use crate::products::{load_with, tenant};
use crate::ui::{Banner, Card, Fields, Load};

const REFRESH_MS: u32 = 5 * 60 * 1000;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct PluginUi {
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub plugins: Vec<PluginContribution>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PluginContribution {
    pub plugin: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub contributions: Value,
    #[serde(default)]
    pub routes: Value,
    #[serde(default)]
    pub screens: Vec<Screen>,
    #[serde(default)]
    pub data_scopes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Screen {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub permission: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingsEntry {
    pub group: String,
    pub path: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NavChild {
    pub parent: String,
    pub path: String,
    pub label: String,
}

pub async fn load(api: &StoreClient) -> Result<PluginUi, ClientError> {
    api.get("/plugin_ui?locale=en").await
}

/// A failed `/plugin_ui` leaves the core shell with no plugin entries.
pub fn contributions_or_empty(result: Result<PluginUi, ClientError>) -> PluginUi {
    match result {
        Ok(ui) => ui,
        Err(err) => {
            leptos::logging::error!("plugin_ui: {err:?}");
            PluginUi::default()
        }
    }
}

fn label_of(entry: &Value) -> String {
    entry
        .get("label")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim_start_matches('@')
        .to_owned()
}

fn entries<'a>(plugin: &'a PluginContribution, key: &str) -> impl Iterator<Item = &'a Value> {
    plugin
        .contributions
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

pub fn settings_entries(ui: &PluginUi) -> Vec<SettingsEntry> {
    let mut out = Vec::new();
    for plugin in &ui.plugins {
        for key in ["navigation", "panels", "pages"] {
            for entry in entries(plugin, key) {
                let Some(group) = entry.get("settings_group").and_then(Value::as_str) else {
                    continue;
                };
                let id = entry
                    .get("page")
                    .and_then(Value::as_str)
                    .or_else(|| entry.get("id").and_then(Value::as_str))
                    .unwrap_or("panel");
                out.push(SettingsEntry {
                    group: group.to_owned(),
                    path: format!("x/{}/{}", plugin.plugin, id),
                    label: label_of(entry),
                });
            }
        }
    }
    out
}

pub fn parent_nav(ui: &PluginUi) -> Vec<NavChild> {
    let mut out = Vec::new();
    for plugin in &ui.plugins {
        for entry in entries(plugin, "navigation") {
            let Some(parent) = entry.get("parent").and_then(Value::as_str) else {
                continue;
            };
            let page = entry
                .get("page")
                .and_then(Value::as_str)
                .or_else(|| entry.get("id").and_then(Value::as_str))
                .unwrap_or("");
            out.push(NavChild {
                parent: parent.to_owned(),
                path: format!("x/{}/{}", plugin.plugin, page),
                label: label_of(entry),
            });
        }
    }
    out
}

thread_local! {
    static NAV_UI: RefCell<Option<ArcRwSignal<PluginUi>>> = const { RefCell::new(None) };
    #[cfg(target_arch = "wasm32")]
    static NAV_STORE: RefCell<String> = const { RefCell::new(String::new()) };
    #[cfg(target_arch = "wasm32")]
    static NAV_RUN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    #[cfg(target_arch = "wasm32")]
    static NAV_WATCH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn nav_ui() -> ArcRwSignal<PluginUi> {
    NAV_UI.with(|slot| {
        let mut slot = slot.borrow_mut();
        if let Some(ui) = slot.clone() {
            return ui;
        }
        let ui = ArcRwSignal::new(PluginUi::default());
        *slot = Some(ui.clone());
        ui
    })
}

/// Runtime plugin rows for the shell. Parent, label, and path match `parent_nav`.
pub fn shell_plugin_nav(client: &AdminClient) -> Vec<PluginNavChild> {
    let ui = nav_ui();
    #[cfg(target_arch = "wasm32")]
    load_nav_ui(client, ui.clone());
    #[cfg(not(target_arch = "wasm32"))]
    let _ = client;
    // A tracked read redraws the store shell and restarts the open page.
    parent_nav(&ui.get_untracked())
        .into_iter()
        .map(|child| PluginNavChild {
            parent: child.parent,
            label: child.label,
            path: child.path,
        })
        .collect()
}

/// Core sidebar path for a plugin `parent` key. Unknown keys are omitted, matching the shell.
pub fn core_nav_path(parent: &str) -> Option<&'static str> {
    Some(match parent {
        "products" => "products",
        "categories" => "products/categories",
        "options" => "products/options",
        "orders" => "orders",
        "inventory" => "inventory",
        "transfers" => "transfers",
        "customers" => "customers",
        "gift_cards" => "loyalty/gift-cards",
        "store_credits" => "loyalty/store-credits",
        "promotions" => "promotions",
        "settings" => "settings",
        _ => return None,
    })
}

#[cfg(target_arch = "wasm32")]
fn store_id_from_path(path: &str) -> Option<String> {
    let rest = path
        .strip_prefix(ecom_dashboard_core::BASE_PATH)?
        .strip_prefix('/')?;
    let store = rest.split('/').next().filter(|store| !store.is_empty())?;
    Some(store.to_owned())
}

#[cfg(target_arch = "wasm32")]
fn load_nav_ui(client: &AdminClient, ui: ArcRwSignal<PluginUi>) {
    let location = use_location();
    if !NAV_WATCH.replace(true) {
        let focus_client = client.clone();
        let focus_ui = ui.clone();
        window_event_listener(leptos::ev::focus, move |_| {
            reload_nav_ui(focus_client.clone(), focus_ui.clone())
        });
        let interval_client = client.clone();
        let interval_ui = ui.clone();
        set_interval(
            move || reload_nav_ui(interval_client.clone(), interval_ui.clone()),
            std::time::Duration::from_millis(u64::from(REFRESH_MS)),
        );
    }
    let Some(store) = store_id_from_path(&location.pathname.get()) else {
        return;
    };
    let same = NAV_STORE.with(|known| known.borrow().as_str() == store);
    if same && NAV_RUN.get() > 0 {
        return;
    }
    NAV_STORE.with(|known| *known.borrow_mut() = store.clone());
    fetch_nav_ui(client.clone(), ui, store);
}

#[cfg(target_arch = "wasm32")]
fn reload_nav_ui(client: AdminClient, ui: ArcRwSignal<PluginUi>) {
    let store = NAV_STORE.with(|known| known.borrow().clone());
    if store.is_empty() {
        return;
    }
    fetch_nav_ui(client, ui, store);
}

#[cfg(target_arch = "wasm32")]
/// Draw parented plugin rows into the live sidebar without rebuilding the open page.
#[cfg(target_arch = "wasm32")]
fn paint_plugin_nav(ui: &PluginUi, store: &str) {
    if store.is_empty() {
        return;
    }
    let document = document();
    let Some(nav) = document
        .query_selector("nav[aria-label='Main']")
        .ok()
        .flatten()
    else {
        return;
    };
    if let Ok(painted) = nav.query_selector_all("[data-plugin-nav]") {
        let mut nodes = Vec::new();
        for index in 0..painted.length() {
            if let Some(node) = painted.item(index) {
                nodes.push(node);
            }
        }
        for node in nodes {
            if let Some(parent) = node.parent_node() {
                let _ = parent.remove_child(&node);
            }
        }
    }
    for child in parent_nav(ui) {
        let Some(parent_path) = core_nav_path(&child.parent) else {
            continue;
        };
        let parent_href = ecom_dashboard_core::store_href(store, parent_path);
        let Ok(Some(parent_link)) = nav.query_selector(&format!("a[href='{parent_href}']")) else {
            continue;
        };
        let Some(item) = parent_link.parent_element() else {
            continue;
        };
        let list = match item.query_selector(":scope > ul").ok().flatten() {
            Some(list) => list,
            None => {
                let Ok(list) = document.create_element("ul") else {
                    continue;
                };
                let _ = item.append_child(&list);
                list
            }
        };
        let href = ecom_dashboard_core::store_href(store, &child.path);
        if nav
            .query_selector(&format!("a[href='{href}']"))
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }
        let Ok(row) = document.create_element("li") else {
            continue;
        };
        let _ = row.set_attribute("data-plugin-nav", "");
        let Ok(link) = document.create_element("a") else {
            continue;
        };
        let _ = link.set_attribute("class", "eu-sidebar-item");
        let _ = link.set_attribute("href", &href);
        let _ = link.set_attribute("title", &child.label);
        link.set_text_content(Some(&child.label));
        let _ = row.append_child(&link);
        let _ = list.append_child(&row);
    }
}

#[cfg(target_arch = "wasm32")]
fn fetch_nav_ui(client: AdminClient, ui: ArcRwSignal<PluginUi>, store: String) {
    let run = NAV_RUN.get() + 1;
    NAV_RUN.set(run);
    let api = client.store(store);
    leptos::task::spawn_local(async move {
        let loaded = contributions_or_empty(load(&api).await);
        if NAV_RUN.get() == run && ui.try_get_untracked().as_ref() != Some(&loaded) {
            ui.try_set(loaded.clone());
            let store = NAV_STORE.with(|known| known.borrow().clone());
            paint_plugin_nav(&loaded, &store);
        }
    });
}

pub fn unavailable(status: &str) -> bool {
    matches!(status, "suspended" | "needs_config")
}

pub fn clamp_height(height: f64, loading: bool) -> u32 {
    let clamped = height.clamp(0.0, 10000.0).round() as u32;
    if loading { clamped.max(320) } else { clamped }
}

pub fn screen_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split('/').next().filter(|host| !host.is_empty())?;
    Some(format!("{scheme}://{host}"))
}

pub fn accept_bridge(origin: &str, source_matches: bool, screen: &str) -> bool {
    source_matches && origin == screen
}

/// A second frame load closes the message port.
pub fn closes_port(loads: u32) -> bool {
    loads > 1
}

/// A generation change rebuilds plugin entries.
pub fn generation_changed(before: u64, after: u64) -> bool {
    before != after
}

/// Init payload for the iframe bridge. Secrets stay off this message.
pub fn bridge_init(plugin: &str, screen: &str, store: &str) -> Value {
    json!({
        "ecom": "ui",
        "v": 1,
        "type": "init",
        "context": {
            "portal": "admin",
            "plugin": plugin,
            "screen": screen,
            "store_id": store,
            "locale": "en",
        },
        "theme": {},
    })
}

pub fn bridge_has_secret(message: &Value) -> bool {
    let text = message.to_string().to_ascii_lowercase();
    ["token", "cookie", "api_base", "authorization"]
        .iter()
        .any(|key| text.contains(key))
}

pub fn declared_route(routes: &Value, route: &str) -> bool {
    routes.get(route).is_some()
}

pub fn bridge_text(plugin: &str, text: &str) -> String {
    format!("{plugin}: {text}")
}

pub fn panel_view(plugin: &PluginContribution, slot: &str) -> String {
    if unavailable(&plugin.status) {
        return t("plugins.unavailable").into();
    }
    entries(plugin, "panels")
        .filter(|entry| entry.get("slot").and_then(Value::as_str) == Some(slot))
        .map(label_of)
        .collect::<Vec<_>>()
        .join(" ")
}

fn contributions_load(api: StoreClient) -> Load<PluginUi> {
    let ui = load_with(api, |api| async move {
        Ok(contributions_or_empty(load(&api).await))
    });
    start_refresh(ui);
    ui
}

pub fn product_panels(api: StoreClient) -> impl IntoView {
    let ui = contributions_load(api.clone());
    view! {
        {ui.view(None, move |loaded: PluginUi| slot_panels(&loaded, "product.form.main", api.clone()))}
    }
}

fn slot_panels(ui: &PluginUi, slot: &str, api: StoreClient) -> impl IntoView + use<> {
    let panels: Vec<_> = ui
        .plugins
        .iter()
        .flat_map(|plugin| {
            let status = plugin.status.clone();
            let plugin_id = plugin.plugin.clone();
            let routes = plugin.routes.clone();
            entries(plugin, "panels")
                .filter(|entry| entry.get("slot").and_then(Value::as_str) == Some(slot))
                .map(|entry| {
                    (
                        plugin_id.clone(),
                        status.clone(),
                        label_of(entry),
                        entry.clone(),
                        routes.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    panels
        .into_iter()
        .map(|(plugin, status, label, entry, routes)| {
            if unavailable(&status) {
                return view! {
                    <Card title=label>
                        <p>{t("plugins.unavailable")}</p>
                    </Card>
                }
                .into_any();
            }
            view! { <PluginPanel api=api.clone() plugin=plugin label=label entry=entry routes=routes/> }
                .into_any()
        })
        .collect_view()
}

#[component]
fn PluginPanel(
    api: StoreClient,
    plugin: String,
    label: String,
    entry: Value,
    routes: Value,
) -> impl IntoView {
    let route = entry
        .get("route")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&routes, &route);
    let data = load_with(api, {
        let plugin = plugin.clone();
        move |api| {
            let plugin = plugin.clone();
            let path = path.clone();
            async move {
                if path.is_empty() {
                    return Ok(Value::Null);
                }
                api.get::<Value>(&format!("/plugins/{plugin}{path}")).await
            }
        }
    });
    let entry_view = entry.clone();
    view! {
        <Card title=label.clone()>
            {data.view_as(None, t("plugins.panel_loading"), t("plugins.panel_error"), move |body: Value| {
                panel_body(&label, &entry_view, &body)
            })}
        </Card>
    }
}

/// Panel body uses the same view rules as a declarative page.
pub fn panel_body(label: &str, entry: &Value, body: &Value) -> AnyView {
    if body.is_null() {
        return view! { <p>{t("plugins.panel_empty")}</p> }.into_any();
    }
    if let Some(table) = entry.get("table") {
        return table_rows(table, body, None);
    }
    if let Some(detail) = entry.get("detail") {
        return detail_rows(label, detail, body);
    }
    detail_rows(label, &json!({}), body)
}

fn route_path(routes: &Value, route: &str) -> String {
    routes
        .get(route)
        .and_then(|row| row.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn route_method(routes: &Value, route: &str) -> &'static str {
    match routes
        .get(route)
        .and_then(|row| row.get("method"))
        .and_then(Value::as_str)
        .unwrap_or("GET")
    {
        "POST" => "POST",
        "PUT" => "PUT",
        "PATCH" => "PATCH",
        "DELETE" => "DELETE",
        _ => "GET",
    }
}

pub fn plugin_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let plugin_id = ctx.id.clone().unwrap_or_default();
    let location = use_location();
    let api = tenant.api.clone();
    let ui = contributions_load(api.clone());
    let href = {
        let tenant = tenant.clone();
        move |path: &str| tenant.href(path)
    };
    let store = tenant.api.store_id().to_owned();
    view! {
        <div class="stack page">
            <a href=href("settings/plugins") class="back">{t("plugins.back")}</a>
            {ui.view_as(None, t("plugins.detail_loading"), t("plugins.detail_error"), move |loaded: PluginUi| {
                let rest = location.pathname.get();
                page_body(loaded, &plugin_id, &rest, api.clone(), store.clone())
            })}
        </div>
    }
}

fn page_tail(path: &str) -> String {
    path.rsplit("/x/")
        .next()
        .unwrap_or("")
        .split('/')
        .skip(1)
        .collect::<Vec<_>>()
        .join("/")
}

pub fn page_kind(ui: &PluginUi, plugin_id: &str, path: &str) -> &'static str {
    let Some(plugin) = ui.plugins.iter().find(|plugin| plugin.plugin == plugin_id) else {
        return "missing";
    };
    if unavailable(&plugin.status) {
        return "unavailable";
    }
    let tail = page_tail(path);
    if plugin.screens.iter().any(|screen| screen.id == tail) {
        return "screen";
    }
    if entries(plugin, "pages").any(|page| {
        page.get("path").and_then(Value::as_str).unwrap_or("") == tail
            || (tail.is_empty()
                && page
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .is_empty())
    }) {
        return "page";
    }
    if entries(plugin, "panels").any(|panel| {
        panel.get("id").and_then(Value::as_str) == Some(tail.as_str()) || tail.is_empty()
    }) {
        return "panel";
    }
    if plugin.screens.is_empty() && !tail.is_empty() {
        return "sandbox";
    }
    "missing"
}

fn page_body(
    ui: PluginUi,
    plugin_id: &str,
    path: &str,
    api: StoreClient,
    store: String,
) -> AnyView {
    match page_kind(&ui, plugin_id, path) {
        "unavailable" => view! { <p>{t("plugins.unavailable")}</p> }.into_any(),
        "sandbox" => view! { <p class="eu-empty">{t("plugins.sandbox_missing")}</p> }.into_any(),
        "missing" => view! { <p class="eu-empty">{t("common.not_found")}</p> }.into_any(),
        "screen" => {
            let plugin = ui
                .plugins
                .into_iter()
                .find(|plugin| plugin.plugin == plugin_id)
                .expect("screen page");
            let tail = page_tail(path);
            let screen = plugin
                .screens
                .iter()
                .find(|screen| screen.id == tail)
                .cloned()
                .expect("screen");
            let label = if plugin.name.is_empty() {
                screen.id.clone()
            } else {
                plugin.name.clone()
            };
            frame(
                plugin.plugin.clone(),
                label,
                screen,
                api,
                store,
                plugin.routes.clone(),
            )
        }
        "page" => {
            let plugin = ui
                .plugins
                .iter()
                .find(|plugin| plugin.plugin == plugin_id)
                .expect("declarative page");
            let tail = page_tail(path);
            let page = entries(plugin, "pages")
                .find(|page| {
                    page.get("path").and_then(Value::as_str).unwrap_or("") == tail
                        || (tail.is_empty()
                            && page
                                .get("path")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .is_empty())
                })
                .cloned()
                .expect("page");
            render_page(plugin, &page, api)
        }
        _ => {
            let plugin = ui
                .plugins
                .into_iter()
                .find(|plugin| plugin.plugin == plugin_id)
                .expect("panel page");
            let tail = page_tail(path);
            let panel = entries(&plugin, "panels")
                .find(|panel| {
                    panel.get("id").and_then(Value::as_str) == Some(tail.as_str())
                        || tail.is_empty()
                })
                .cloned()
                .expect("panel");
            let label = label_of(&panel);
            view! {
                <header class="page-header"><h1>{label.clone()}</h1></header>
                <PluginPanel
                    api=api
                    plugin=plugin.plugin
                    label=label
                    entry=panel
                    routes=plugin.routes
                />
            }
            .into_any()
        }
    }
}

fn render_page(plugin: &PluginContribution, page: &Value, api: StoreClient) -> AnyView {
    let label = label_of(page);
    if let Some(table) = page.get("table") {
        return table_page(plugin, label, table, page, api);
    }
    if page.get("detail").is_some() {
        return detail_page(plugin, label, page, api);
    }
    form_page(plugin, label, page, api)
}

fn cell_text(row: &Value, key: &str, format: &str) -> String {
    let value = row.get(key).cloned().unwrap_or(Value::Null);
    match format {
        "money" => {
            let amount = value
                .get("amount")
                .and_then(Value::as_str)
                .or_else(|| value.as_str())
                .unwrap_or("");
            let currency = value.get("currency").and_then(Value::as_str).unwrap_or("");
            if currency.is_empty() {
                amount.to_owned()
            } else {
                format_money(amount, currency)
            }
        }
        "boolean" => match value.as_bool() {
            Some(true) => t("plugins.yes").into(),
            Some(false) => t("options.none").into(),
            None => String::new(),
        },
        _ => match value {
            Value::Null => String::new(),
            Value::String(text) => text,
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            other => other.to_string(),
        },
    }
}

fn path_value(body: &Value, path: &str) -> Value {
    let mut current = body;
    for part in path.trim_start_matches("$data.").split('.') {
        if part.is_empty() {
            continue;
        }
        current = match current.get(part) {
            Some(next) => next,
            None => return Value::Null,
        };
    }
    current.clone()
}

/// Table body with owned column labels for this render.
pub fn table_rows(table: &Value, body: &Value, row_href: Option<&str>) -> AnyView {
    let columns = table
        .get("columns")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let rows = body
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .or_else(|| body.as_array().cloned())
        .unwrap_or_default();
    if rows.is_empty() {
        let empty = table
            .get("empty")
            .and_then(Value::as_str)
            .unwrap_or(t("plugins.table_empty_body"));
        return view! { <p class="eu-empty">{empty.to_owned()}</p> }.into_any();
    }
    let heads: Vec<String> = columns
        .iter()
        .map(|column| {
            column
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let body_rows = rows
        .into_iter()
        .map(|row| {
            let cells = columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    let key = column.get("key").and_then(Value::as_str).unwrap_or("");
                    let format = column
                        .get("format")
                        .and_then(Value::as_str)
                        .unwrap_or("text");
                    let text = cell_text(&row, key, format);
                    if index == 0 {
                        if let Some(base) = row_href {
                            let id = row.get("id").and_then(Value::as_str).unwrap_or("");
                            let href = format!("{base}/{id}");
                            return view! { <td><a href=href>{text}</a></td> }.into_any();
                        }
                    }
                    view! { <td>{text}</td> }.into_any()
                })
                .collect_view();
            view! { <tr>{cells}</tr> }
        })
        .collect_view();
    // ecom_ui::Table takes &'static labels. Plugin labels stay owned for this render.
    view! {
        <div class="eu-table" tabindex="0">
            <table>
                <thead>
                    <tr>
                        {heads
                            .into_iter()
                            .map(|name| view! { <th scope="col">{name}</th> })
                            .collect_view()}
                    </tr>
                </thead>
                <tbody>{body_rows}</tbody>
            </table>
        </div>
    }
    .into_any()
}

/// Detail body rendered as card read rows.
pub fn detail_rows(label: &str, detail: &Value, body: &Value) -> AnyView {
    let sections = detail
        .get("sections")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if sections.is_empty() {
        let rows = body
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, value)| {
                let text = match value {
                    Value::String(text) => text.clone(),
                    Value::Number(number) => number.to_string(),
                    Value::Bool(flag) => flag.to_string(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                let key = key.clone();
                view! {
                    <div>
                        <dt class="eu-label">{key}</dt>
                        <dd>{text}</dd>
                    </div>
                }
            })
            .collect_view();
        return view! {
            <Card title=label.to_owned()>
                <dl class="totals">{rows}</dl>
            </Card>
        }
        .into_any();
    }
    let cards = sections
        .into_iter()
        .map(|section| {
            let title = section
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(label)
                .to_owned();
            let rows = section
                .get("items")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|item| {
                    let name = item
                        .get("label")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let path = item.get("value").and_then(Value::as_str).unwrap_or("");
                    let format = item.get("format").and_then(Value::as_str).unwrap_or("text");
                    let value = path_value(body, path);
                    let text = cell_text(&json!({ "value": value }), "value", format);
                    view! {
                        <div>
                            <dt class="eu-label">{name}</dt>
                            <dd>{text}</dd>
                        </div>
                    }
                })
                .collect_view();
            view! {
                <Card title=title>
                    <dl class="totals">{rows}</dl>
                </Card>
            }
        })
        .collect_view();
    view! { <div class="stack">{cards}</div> }.into_any()
}

fn table_page(
    plugin: &PluginContribution,
    label: String,
    table: &Value,
    page: &Value,
    api: StoreClient,
) -> AnyView {
    let columns = table
        .get("columns")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(1);
    let search_on = table
        .get("search")
        .is_some_and(|value| value != &Value::Bool(false));
    let default_sort = table
        .get("default_sort")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let row_link = table
        .get("row_link")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let route = page
        .get("route")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&plugin.routes, &route);
    let plugin_id = plugin.plugin.clone();
    let search = RwSignal::new(String::new());
    let typed = RwSignal::new(String::new());
    let sort = RwSignal::new(default_sort);
    let rows = load_with(api, move |api| {
        let plugin_id = plugin_id.clone();
        let path = path.clone();
        let query = search.get();
        let sort = sort.get();
        async move {
            let mut url = format!("/plugins/{plugin_id}{path}");
            let mut params = Vec::new();
            if !query.is_empty() {
                params.push(format!("search={}", crate::api::encode(&query)));
            }
            if !sort.is_empty() {
                params.push(format!("sort={}", crate::api::encode(&sort)));
            }
            if !params.is_empty() {
                url.push('?');
                url.push_str(&params.join("&"));
            }
            api.get::<crate::api::List<Value>>(&url).await
        }
    });
    let table = table.clone();
    let loading = t("plugins.page_loading").replace("{page}", &label);
    let error = t("plugins.page_error").replace("{page}", &label);
    let link = row_link.map(|page| format!("x/{}/{page}", plugin.plugin));
    view! {
        <header class="page-header"><h1>{label}</h1></header>
        {search_on.then(|| view! {
            <form class="search" role="search" on:submit=move |event| {
                event.prevent_default();
                search.set(typed.get_untracked());
            }>
                <TextField id="plugin-search" label=t("plugins.search") value=typed kind="search"/>
                <Button variant=ButtonVariant::Outline submit=true>{t("plugins.search_submit")}</Button>
            </form>
        })}
        {rows.view_as(Some(columns.max(1)), loading, error, move |list: crate::api::List<Value>| {
            table_rows(&table, &json!({ "data": list.data }), link.as_deref())
        })}
    }
    .into_any()
}

fn detail_page(
    plugin: &PluginContribution,
    label: String,
    page: &Value,
    api: StoreClient,
) -> AnyView {
    let route = page
        .get("route")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&plugin.routes, &route);
    let plugin_id = plugin.plugin.clone();
    let record = load_with(api, move |api| {
        let plugin_id = plugin_id.clone();
        let path = path.clone();
        async move {
            api.get::<Value>(&format!("/plugins/{plugin_id}{path}"))
                .await
        }
    });
    let detail = page.get("detail").cloned().unwrap_or(json!({}));
    let loading = t("plugins.page_loading").replace("{page}", &label);
    let error = t("plugins.page_error").replace("{page}", &label);
    view! {
        <header class="page-header"><h1>{label.clone()}</h1></header>
        {record.view_as(None, loading, error, move |body: Value| {
            detail_rows(&label, &detail, &body)
        })}
    }
    .into_any()
}

/// Save body for a declarative form. Callers must not post an empty object.
pub fn form_submit_body(
    schema: &Value,
    values: &BTreeMap<String, String>,
    checks: &BTreeMap<String, bool>,
) -> Option<Value> {
    let body = crate::settings_plugins::declarative_body(schema, values, checks);
    let empty = body.as_object().is_none_or(|map| map.is_empty());
    (!empty).then_some(body)
}

fn form_page(
    plugin: &PluginContribution,
    label: String,
    page: &Value,
    api: StoreClient,
) -> AnyView {
    let form = page.get("form").cloned().unwrap_or_else(|| page.clone());
    let schema = form
        .get("schema")
        .cloned()
        .or_else(|| page.get("schema").cloned())
        .unwrap_or(json!({ "type": "object", "properties": {} }));
    let submit = form
        .get("submit")
        .or_else(|| page.get("route"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&plugin.routes, &submit);
    let method = route_method(&plugin.routes, &submit);
    let plugin_id = plugin.plugin.clone();
    let values = RwSignal::new(BTreeMap::<String, String>::new());
    let checks = RwSignal::new(BTreeMap::<String, bool>::new());
    let errors = RwSignal::new(Fields::new());
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let save_label = t("plugins.save_page").replace("{page}", &label);
    let saving = t("plugins.saving_page").replace("{page}", &label);
    view! {
        <header class="page-header"><h1>{label}</h1></header>
        <p>{t("plugins.form_help")}</p>
        <Banner message=notice tone="success"/>
        <Banner message=error/>
        {crate::settings_plugins::declarative_form(schema.clone(), true, busy, values, checks, errors)}
        <Button disabled=busy loading=busy on_click=Callback::new({
            let api = api.clone();
            let schema = schema.clone();
            move |_| {
                let Some(body) = form_submit_body(&schema, &values.get_untracked(), &checks.get_untracked()) else {
                    error.set(Some(t("plugins.form_error").into()));
                    return;
                };
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                let api = api.clone();
                let plugin_id = plugin_id.clone();
                let path = path.clone();
                crate::ui::spawn_write(async move {
                    match api.request::<Value>(method, &format!("/plugins/{plugin_id}{path}"), Some(body)).await {
                        Ok(_) => notice.set(Some(t("plugins.saved_page").into())),
                        Err(err) => error.set(Some(crate::ui::write_error(&err, t("plugins.form_error"), &[]))),
                    }
                    busy.set(false);
                });
            }
        })>{move || if busy.get() { saving.clone() } else { save_label.clone() }}</Button>
    }
    .into_any()
}

pub fn frame(
    plugin: String,
    label: String,
    screen: Screen,
    api: StoreClient,
    store: String,
    routes: Value,
) -> AnyView {
    frame_view(plugin, label, screen, api, store, routes)
}

#[component]
fn PluginFrame(
    plugin: String,
    label: String,
    screen: Screen,
    api: StoreClient,
    store: String,
    routes: Value,
) -> impl IntoView {
    let origin = screen_origin(&screen.url).unwrap_or_default();
    if origin.is_empty() {
        return view! { <p class="eu-empty">{t("plugins.sandbox_missing")}</p> }.into_any();
    }
    let nonce = nonce();
    let src = format!("{}#n={nonce}", screen.url);
    let height = RwSignal::new(clamp_height(320.0, true));
    let phase = RwSignal::new("loading");
    let loads = RwSignal::new(0u32);
    let frame_ref = NodeRef::<leptos::html::Iframe>::new();
    let toast = RwSignal::new(None::<String>);
    let confirm_open = RwSignal::new(false);
    let confirm_text = RwSignal::new(String::new());
    let screen_origin = origin.clone();
    let hello_nonce = nonce.clone();
    let plugin_id = plugin.clone();
    let screen_id = screen.id.clone();
    let plugin_name = label.clone();

    #[cfg(target_arch = "wasm32")]
    {
        let origin = screen_origin.clone();
        let nonce = hello_nonce.clone();
        let plugin = plugin_id.clone();
        let screen = screen_id.clone();
        let store = store.clone();
        let api = api.clone();
        let routes = routes.clone();
        let name = plugin_name.clone();
        window_event_listener(leptos::ev::message, move |event| {
            let Some(frame) = frame_ref.get_untracked() else {
                return;
            };
            let source_matches =
                frame
                    .content_window()
                    .zip(event.source())
                    .is_some_and(|(window, source)| {
                        leptos::wasm_bindgen::JsValue::from(window)
                            == leptos::wasm_bindgen::JsValue::from(source)
                    });
            if !accept_bridge(&event.origin(), source_matches, &origin) {
                return;
            }
            let Some(data) = event.data().as_string().or_else(|| js_json(&event.data())) else {
                return;
            };
            let Ok(message) = serde_json::from_str::<Value>(&data) else {
                return;
            };
            match message.get("type").and_then(Value::as_str) {
                Some("hello")
                    if message.get("nonce").and_then(Value::as_str) == Some(nonce.as_str())
                        && phase.get_untracked() == "loading" =>
                {
                    phase.set("ready");
                    open_port(
                        &frame,
                        &origin,
                        &plugin,
                        &screen,
                        &store,
                        api.clone(),
                        routes.clone(),
                        height,
                        phase,
                        toast,
                        confirm_open,
                        confirm_text,
                        name.clone(),
                    );
                }
                Some("resize") if phase.get_untracked() != "reload" => {
                    let next = message.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                    height.set(clamp_height(next, phase.get_untracked() == "loading"));
                }
                Some("ready") => phase.set("ready"),
                _ => {}
            }
        });
        let timeout_phase = phase;
        set_timeout(
            move || {
                if timeout_phase.try_get_untracked() == Some("loading") {
                    timeout_phase.set("timeout");
                }
            },
            std::time::Duration::from_secs(10),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (
            frame_ref,
            screen_origin,
            hello_nonce,
            plugin_id,
            screen_id,
            api,
            store,
            routes,
            plugin_name,
            toast,
            confirm_open,
            confirm_text,
        );
    }

    let title = label.clone();
    view! {
        <header class="page-header"><h1>{label}</h1></header>
        <Banner message=toast tone="success"/>
        {move || {
            let text = confirm_text.get();
            (!text.is_empty()).then(|| view! { <p>{text}</p> })
        }}
        <ConfirmDialog
            open=confirm_open
            title=t("plugins.bridge_confirm")
            message=t("plugins.bridge_confirm")
            confirm_label=t("plugins.bridge_confirm")
            dismiss_label=t("plugins.bridge_dismiss")
            destructive=false
            on_confirm=Callback::new(move |()| confirm_open.set(false))
        />
        {move || match phase.get() {
            "timeout" => view! {
                <p>{t("plugins.screen_timeout")}</p>
                <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                    phase.set("loading");
                    loads.set(0);
                    height.set(clamp_height(320.0, true));
                })>{t("plugins.screen_retry")}</Button>
            }
            .into_any(),
            "reload" => view! {
                <p>{t("plugins.screen_reload")}</p>
                <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                    phase.set("loading");
                    loads.set(0);
                })>{t("plugins.screen_retry")}</Button>
            }
            .into_any(),
            _ => view! {
                <p class="eu-label" role="status">{t("plugins.screen_loading")}</p>
                <iframe
                    node_ref=frame_ref
                    title=title.clone()
                    src=src.clone()
                    sandbox="allow-scripts allow-same-origin allow-forms"
                    referrerpolicy="no-referrer"
                    allow=""
                    style=move || format!("width:100%;height:{}px;border:0", height.get())
                    on:load=move |_| {
                        let next = loads.get_untracked() + 1;
                        loads.set(next);
                        if closes_port(next) {
                            close_port();
                            phase.set("reload");
                        }
                    }
                ></iframe>
            }
            .into_any(),
        }}
    }
    .into_any()
}

fn frame_view(
    plugin: String,
    label: String,
    screen: Screen,
    api: StoreClient,
    store: String,
    routes: Value,
) -> AnyView {
    view! { <PluginFrame plugin=plugin label=label screen=screen api=api store=store routes=routes/> }
        .into_any()
}

fn nonce() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        let mut bytes = [0u8; 8];
        if let Some(window) = web_sys::window() {
            let crypto = window.crypto().ok();
            if let Some(crypto) = crypto {
                let _ = crypto.get_random_values_with_u8_array(&mut bytes);
            }
        }
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        "test-nonce".into()
    }
}

#[cfg(target_arch = "wasm32")]
fn js_json(value: &leptos::wasm_bindgen::JsValue) -> Option<String> {
    web_sys::js_sys::JSON::stringify(value)
        .ok()
        .and_then(|text| text.as_string())
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static PORT: std::cell::RefCell<Option<web_sys::MessagePort>> = const { std::cell::RefCell::new(None) };
}

fn close_port() {
    #[cfg(target_arch = "wasm32")]
    PORT.with(|slot| {
        if let Some(port) = slot.borrow_mut().take() {
            port.close();
        }
    });
}

#[cfg(target_arch = "wasm32")]
fn open_port(
    frame: &web_sys::HtmlIFrameElement,
    origin: &str,
    plugin: &str,
    screen: &str,
    store: &str,
    api: StoreClient,
    routes: Value,
    height: RwSignal<u32>,
    phase: RwSignal<&'static str>,
    toast: RwSignal<Option<String>>,
    confirm_open: RwSignal<bool>,
    confirm_text: RwSignal<String>,
    plugin_name: String,
) {
    use leptos::wasm_bindgen::{JsCast, closure::Closure};
    let Some(window) = frame.content_window() else {
        return;
    };
    let Ok(channel) = web_sys::MessageChannel::new() else {
        return;
    };
    close_port();
    let port = channel.port1();
    let remote = channel.port2();
    let api = StoredValue::new(api);
    let plugin = plugin.to_owned();
    let plugin_for_port = plugin.clone();
    let routes = StoredValue::new(routes);
    let reply = port.clone();
    let on_message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let Some(text) = event.data().as_string().or_else(|| js_json(&event.data())) else {
                return;
            };
            let Ok(message) = serde_json::from_str::<Value>(&text) else {
                return;
            };
            match message.get("type").and_then(Value::as_str) {
                Some("resize") => {
                    let next = message.get("height").and_then(Value::as_f64).unwrap_or(0.0);
                    height.set(clamp_height(next, false));
                }
                Some("ready") => phase.set("ready"),
                Some("request") => {
                    let api = api.get_value();
                    let plugin = plugin_for_port.clone();
                    let routes = routes.get_value();
                    let reply = reply.clone();
                    let name = plugin_name.clone();
                    leptos::task::spawn_local(async move {
                        let id = message.get("id").cloned().unwrap_or(Value::Null);
                        let call = message.get("call").cloned().unwrap_or(Value::Null);
                        let result = answer_call(
                            &api,
                            &plugin,
                            &routes,
                            &call,
                            toast,
                            confirm_open,
                            confirm_text,
                            &name,
                        )
                        .await;
                        let response = json!({ "type": "response", "id": id, "result": result });
                        let _ = reply.post_message(&wasm_bindgen_string(&response.to_string()));
                    });
                }
                _ => {}
            }
        });
    port.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    port.start();
    PORT.with(|slot| *slot.borrow_mut() = Some(port));
    let init = bridge_init(&plugin, screen, store);
    let ports = js_sys::Array::of1(&remote);
    let _ =
        window.post_message_with_transfer(&wasm_bindgen_string(&init.to_string()), origin, &ports);
}

#[cfg(target_arch = "wasm32")]
async fn answer_call(
    api: &StoreClient,
    plugin: &str,
    routes: &Value,
    call: &Value,
    toast: RwSignal<Option<String>>,
    confirm_open: RwSignal<bool>,
    confirm_text: RwSignal<String>,
    plugin_name: &str,
) -> Value {
    let kind = call
        .get("call")
        .or_else(|| call.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match kind {
        "route" => {
            let route = call.get("route").and_then(Value::as_str).unwrap_or("");
            if !declared_route(routes, route) {
                return json!({ "Err": { "code": "undeclared_route", "message": route } });
            }
            let path = fill_path(
                &route_path(routes, route),
                call.get("params").unwrap_or(&Value::Null),
            );
            let method = route_method(routes, route);
            let body = call.get("body").cloned();
            match api
                .request::<Value>(method, &format!("/plugins/{plugin}{path}"), body)
                .await
            {
                Ok(value) => json!({ "Ok": value }),
                Err(err) => {
                    json!({ "Err": { "code": "route_failed", "message": format!("{err:?}") } })
                }
            }
        }
        "data.get" | "data.list" | "data.create" | "data.update" | "data.delete" => {
            let mut body = call.clone();
            let op = kind.trim_start_matches("data.");
            if let Some(map) = body.as_object_mut() {
                map.insert("op".into(), json!(op));
            }
            match api
                .request::<Value>("POST", &format!("/plugin_ui/{plugin}/data"), Some(body))
                .await
            {
                Ok(value) => json!({ "Ok": value }),
                Err(err) => {
                    json!({ "Err": { "code": "data_failed", "message": format!("{err:?}") } })
                }
            }
        }
        "toast" => {
            let title = call.get("title").and_then(Value::as_str).unwrap_or("");
            toast.set(Some(bridge_text(plugin_name, title)));
            json!({ "Ok": null })
        }
        "confirm" => {
            let text = call.get("message").and_then(Value::as_str).unwrap_or("");
            confirm_text.set(bridge_text(plugin_name, text));
            confirm_open.set(true);
            json!({ "Ok": true })
        }
        "navigate" | "invalidate" | "pick_resource" | "open_external" => json!({ "Ok": null }),
        _ => json!({ "Err": { "code": "unknown_call", "message": kind } }),
    }
}

pub fn fill_path(path: &str, params: &Value) -> String {
    let mut out = path.to_owned();
    if let Some(map) = params.as_object() {
        for (key, value) in map {
            let text = value
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| value.to_string());
            out = out.replace(&format!("{{{key}}}"), &crate::api::encode(&text));
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
fn wasm_bindgen_string(text: &str) -> leptos::wasm_bindgen::JsValue {
    leptos::wasm_bindgen::JsValue::from_str(text)
}

pub fn start_refresh(ui: Load<PluginUi>) {
    #[cfg(target_arch = "wasm32")]
    {
        window_event_listener(leptos::ev::focus, move |_| ui.reload());
        set_interval(
            move || ui.reload(),
            std::time::Duration::from_millis(u64::from(REFRESH_MS)),
        );
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (ui, REFRESH_MS);
    }
}
