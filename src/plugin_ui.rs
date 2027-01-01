//! Declarative plugin contributions and the sandboxed screen host.

use ecom_dashboard_core::{ClientError, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use serde_json::Value;

use crate::locale::t;
use crate::products::{load_with, tenant};
use crate::ui::Card;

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

pub fn product_panels(api: StoreClient) -> impl IntoView {
    let ui = load_with(api.clone(), |api| async move {
        Ok(contributions_or_empty(load(&api).await))
    });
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
    view! {
        <Card title=label.clone()>
            {data.view_as(None, t("plugins.panel_loading"), t("plugins.panel_error"), move |body: Value| {
                if body.is_null() {
                    return view! { <p>{t("plugins.panel_empty")}</p> }.into_any();
                }
                view! { <pre class="eu-label">{body.to_string()}</pre> }.into_any()
            })}
        </Card>
    }
}

fn route_path(routes: &Value, route: &str) -> String {
    routes
        .get(route)
        .and_then(|row| row.get("path"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

pub fn plugin_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let plugin_id = ctx.id.clone().unwrap_or_default();
    let location = use_location();
    let api = tenant.api.clone();
    let ui = load_with(api.clone(), |api| async move { load(&api).await });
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
            frame(plugin.plugin.clone(), label, screen, api, store)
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

fn table_page(
    plugin: &PluginContribution,
    label: String,
    table: &Value,
    page: &Value,
    api: StoreClient,
) -> AnyView {
    let columns: Vec<String> = table
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|column| {
            column
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let keys: Vec<String> = table
        .get("columns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|column| {
            column
                .get("key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        })
        .collect();
    let empty = table
        .get("empty")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| t("plugins.table_empty").replace("{page}", &label));
    let route = page
        .get("route")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&plugin.routes, &route);
    let plugin_id = plugin.plugin.clone();
    let rows = load_with(api, move |api| {
        let plugin_id = plugin_id.clone();
        let path = path.clone();
        async move {
            api.get::<crate::api::List<Value>>(&format!("/plugins/{plugin_id}{path}"))
                .await
        }
    });
    let loading = t("plugins.page_loading").replace("{page}", &label);
    let error = t("plugins.page_error").replace("{page}", &label);
    view! {
        <header class="page-header"><h1>{label}</h1></header>
        {rows.view_as(Some(columns.len().max(1)), Box::leak(loading.into_boxed_str()), Box::leak(error.into_boxed_str()), move |list: crate::api::List<Value>| {
            if list.data.is_empty() {
                return view! { <p class="eu-empty">{empty.clone()}</p> }.into_any();
            }
            let body = list
                .data
                .into_iter()
                .map(|row| {
                    let cells = keys
                        .iter()
                        .map(|key| {
                            let text = row.get(key).map(Value::to_string).unwrap_or_default();
                            view! { <td>{text}</td> }
                        })
                        .collect_view();
                    view! { <tr>{cells}</tr> }
                })
                .collect_view();
            let heads = columns
                .iter()
                .map(|name| {
                    let name = name.clone();
                    view! { <th scope="col">{name}</th> }
                })
                .collect_view();
            view! {
                <div class="eu-table" tabindex="0">
                    <table>
                        <thead><tr>{heads}</tr></thead>
                        <tbody>{body}</tbody>
                    </table>
                </div>
            }
            .into_any()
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
    let loading = t("plugins.page_loading").replace("{page}", &label);
    let error = t("plugins.page_error").replace("{page}", &label);
    view! {
        <header class="page-header"><h1>{label.clone()}</h1></header>
        {record.view_as(None, Box::leak(loading.into_boxed_str()), Box::leak(error.into_boxed_str()), move |body: Value| {
            view! {
                <Card title=label.clone()>
                    <pre class="eu-label">{body.to_string()}</pre>
                </Card>
            }
        })}
    }
    .into_any()
}

fn form_page(
    plugin: &PluginContribution,
    label: String,
    page: &Value,
    api: StoreClient,
) -> AnyView {
    let route = page
        .get("route")
        .or_else(|| page.get("form").and_then(|form| form.get("submit")))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let path = route_path(&plugin.routes, &route);
    let plugin_id = plugin.plugin.clone();
    let save_label = t("plugins.save_page").replace("{page}", &label);
    view! {
        <header class="page-header"><h1>{label}</h1></header>
        <p>{t("plugins.form_help")}</p>
        <Button on_click=Callback::new({
            let api = api.clone();
            move |_| {
                let api = api.clone();
                let plugin_id = plugin_id.clone();
                let path = path.clone();
                crate::ui::spawn_write(async move {
                    let _ = api
                        .request::<Value>("POST", &format!("/plugins/{plugin_id}{path}"), Some(Value::Object(Default::default())))
                        .await;
                });
            }
        })>{save_label}</Button>
    }
    .into_any()
}

pub fn frame(
    plugin: String,
    label: String,
    screen: Screen,
    api: StoreClient,
    store: String,
) -> AnyView {
    frame_view(plugin, label, screen, api, store)
}

#[component]
fn PluginFrame(
    plugin: String,
    label: String,
    screen: Screen,
    api: StoreClient,
    store: String,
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
    let screen_origin = origin.clone();
    let hello_nonce = nonce.clone();
    let plugin_id = plugin.clone();
    let screen_id = screen.id.clone();

    #[cfg(target_arch = "wasm32")]
    {
        let origin = screen_origin.clone();
        let nonce = hello_nonce.clone();
        let plugin = plugin_id.clone();
        let screen = screen_id.clone();
        let store = store.clone();
        let api = api.clone();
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
                        height,
                        phase,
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
        );
    }

    let title = label.clone();
    view! {
        <header class="page-header"><h1>{label}</h1></header>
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
                        if next > 1 {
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
) -> AnyView {
    view! { <PluginFrame plugin=plugin label=label screen=screen api=api store=store/> }.into_any()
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
fn open_port(
    frame: &web_sys::HtmlIFrameElement,
    origin: &str,
    plugin: &str,
    screen: &str,
    store: &str,
    api: StoreClient,
    height: RwSignal<u32>,
    phase: RwSignal<&'static str>,
) {
    use leptos::wasm_bindgen::{JsCast, closure::Closure};
    let Some(window) = frame.content_window() else {
        return;
    };
    let Ok(channel) = web_sys::MessageChannel::new() else {
        return;
    };
    let port = channel.port1();
    let remote = channel.port2();
    let api = StoredValue::new(api);
    let plugin = plugin.to_owned();
    let plugin_for_port = plugin.clone();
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
                    let id = message.get("id").cloned().unwrap_or(Value::Null);
                    leptos::task::spawn_local(async move {
                        let route = message
                            .pointer("/call/route")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let path = format!("/plugins/{plugin}/{route}");
                        let _ = (id, path, api);
                    });
                }
                _ => {}
            }
        });
    port.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    port.start();
    let init = serde_json::json!({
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
    });
    let ports = js_sys::Array::of1(&remote);
    let _ =
        window.post_message_with_transfer(&wasm_bindgen_string(&init.to_string()), origin, &ports);
}

#[cfg(target_arch = "wasm32")]
fn wasm_bindgen_string(text: &str) -> leptos::wasm_bindgen::JsValue {
    leptos::wasm_bindgen::JsValue::from_str(text)
}

pub fn start_refresh() {
    #[cfg(target_arch = "wasm32")]
    {
        let tick = RwSignal::new(0u32);
        set_interval(
            move || tick.update(|n| *n = n.wrapping_add(1)),
            std::time::Duration::from_millis(u64::from(REFRESH_MS)),
        );
        window_event_listener(leptos::ev::focus, move |_| {
            tick.update(|n| *n = n.wrapping_add(1));
        });
        let _ = tick;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = REFRESH_MS;
    }
}
