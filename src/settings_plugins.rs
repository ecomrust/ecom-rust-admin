//! Plugins list, capability decisions, store enablement, and schema configuration.

use std::collections::{BTreeMap, BTreeSet};

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::{Call, List, encode};
use crate::locale::t;
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, Checkbox, Choices, Copyable, EmptyState, Field, Fields, Header, Load, Select,
    error_for, known_error, spawn_write,
};

pub const PAGE: &str = "settings/plugins";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Capability {
    pub kind: String,
    #[serde(default)]
    pub value: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StorePlugin {
    pub plugin: String,
    pub name: String,
    pub version: String,
    pub version_status: String,
    pub status: String,
    #[serde(default)]
    pub active_version: String,
    #[serde(default)]
    pub standby_version: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<Capability>,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub secret_keys: Vec<String>,
    #[serde(default)]
    pub internal_keys: Vec<String>,
    #[serde(default)]
    pub config_schema: Value,
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_plugins")
}

fn status_key(status: &str) -> &'static str {
    match status {
        "pending_approval" => t("plugins.status.pending_approval"),
        "approved" => t("plugins.status.approved"),
        "active" => t("plugins.status.active"),
        "standby" => t("plugins.status.standby"),
        "retired" => t("plugins.status.retired"),
        "rejected" => t("plugins.status.rejected"),
        "requested" => t("plugins.status.requested"),
        "granted" => t("plugins.status.granted"),
        "denied" => t("plugins.status.denied"),
        "disabled" => t("plugins.status.disabled"),
        "enabled" => t("plugins.status.enabled"),
        "needs_config" => t("plugins.status.needs_config"),
        "suspended" => t("plugins.status.suspended"),
        "ok" => t("plugins.status.ok"),
        "failed" => t("plugins.status.failed"),
        _ => t("plugins.status.unknown"),
    }
}

pub fn approval_of(plugin: &StorePlugin) -> &'static str {
    if plugin
        .capabilities
        .iter()
        .any(|row| row.status == "requested")
    {
        "requested"
    } else {
        "approved"
    }
}

pub fn enable_allowed(plugin: &StorePlugin) -> bool {
    plugin.version_status == "active"
        && plugin
            .capabilities
            .iter()
            .all(|row| row.status != "requested")
}

pub async fn plugins(api: &StoreClient) -> Result<Vec<StorePlugin>, ClientError> {
    Ok(api.get::<List<StorePlugin>>("/store_plugins").await?.data)
}

pub async fn plugin(api: &StoreClient, id: &str) -> Result<StorePlugin, ClientError> {
    api.get(&format!("/store_plugins/{}", encode(id))).await
}

pub fn plugin_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    known_error(
        err,
        &[
            ("plugin_not_installed", t("plugins.not_installed")),
            ("invalid_config", t("plugins.invalid_config")),
            ("connection_failed", t("plugins.connection_failed")),
            ("plugin_in_use", t("plugins.in_use")),
            ("conflict", t("plugins.conflict")),
            ("stale_object", t("plugins.conflict")),
            ("plugin_not_active", t("plugins.not_active")),
        ],
        banner,
        shown,
    )
}

fn badge(status: &str) -> impl IntoView + use<> {
    let success = matches!(status, "enabled" | "granted" | "active" | "ok" | "approved");
    view! { <span class="eu-badge" data-tone=success.then_some("success")>{status_key(status)}</span> }
}

pub fn plugin_rows(rows: Vec<StorePlugin>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|row| {
            let path = href(&format!("{PAGE}/{}", row.plugin));
            let approval = approval_of(&row);
            view! {
                <tr>
                    <td>
                        <a href=path>{row.name.clone()}</a>
                        <div class="eu-label">{row.plugin.clone()}</div>
                    </td>
                    <td>{row.version.clone()}</td>
                    <td>{badge(&row.version_status)}</td>
                    <td>{badge(&row.status)}</td>
                    <td>{badge(approval)}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("plugins.col_plugin"),
            t("plugins.col_version"),
            t("plugins.col_version_status"),
            t("plugins.col_store_status"),
            t("plugins.col_approval"),
        ]>{body}</Table>
    }
}

fn capability_value(row: &Capability) -> String {
    if row.value.is_empty() || row.value == "true" {
        t("plugins.yes").into()
    } else {
        row.value.clone()
    }
}

pub fn capability_rows(
    plugin: &StorePlugin,
    writable: bool,
    choices: RwSignal<BTreeMap<String, String>>,
) -> impl IntoView + use<> {
    if plugin.capabilities.is_empty() {
        return view! {
            <EmptyState heading=t("plugins.capabilities_empty") body=t("plugins.capabilities_empty_body")/>
        }
        .into_any();
    }
    plugin
        .capabilities
        .clone()
        .into_iter()
        .map(|row| {
            let key = format!("{}:{}", row.kind, row.value);
            let legend = format!("{} {}", row.kind, capability_value(&row));
            let requested = row.status == "requested" && writable;
            view! {
                <div class="stack tight">
                    <p>
                        <span>{row.kind.clone()}</span>
                        " "
                        <span>{capability_value(&row)}</span>
                        " "
                        {badge(&row.status)}
                    </p>
                    {requested.then(|| {
                        let grant_key = key.clone();
                        let deny_key = key.clone();
                        view! {
                            <fieldset class="plain">
                                <legend class="small">{legend}</legend>
                                <div class="checks">
                                    <label class="check">
                                        <input
                                            type="radio"
                                            name=key.clone()
                                            value="granted"
                                            on:change=move |_| {
                                                choices.update(|map| {
                                                    map.insert(grant_key.clone(), "granted".into());
                                                });
                                            }
                                        />
                                        <span>{t("plugins.grant")}</span>
                                    </label>
                                    <label class="check">
                                        <input
                                            type="radio"
                                            name=key.clone()
                                            value="denied"
                                            on:change=move |_| {
                                                choices.update(|map| {
                                                    map.insert(deny_key.clone(), "denied".into());
                                                });
                                            }
                                        />
                                        <span>{t("plugins.deny")}</span>
                                    </label>
                                </div>
                            </fieldset>
                        }
                    })}
                </div>
            }
        })
        .collect_view()
        .into_any()
}

pub fn decisions_ready(plugin: &StorePlugin, choices: &BTreeMap<String, String>) -> bool {
    plugin
        .capabilities
        .iter()
        .filter(|row| row.status == "requested")
        .all(|row| {
            matches!(
                choices
                    .get(&format!("{}:{}", row.kind, row.value))
                    .map(String::as_str),
                Some("granted" | "denied")
            )
        })
}

pub fn capability_body(plugin: &StorePlugin, choices: &BTreeMap<String, String>) -> Option<Value> {
    if !decisions_ready(plugin, choices) {
        return None;
    }
    let decisions: Vec<_> = plugin
        .capabilities
        .iter()
        .filter(|row| row.status == "requested")
        .map(|row| {
            json!({
                "kind": row.kind,
                "value": row.value,
                "status": choices[&format!("{}:{}", row.kind, row.value)],
            })
        })
        .collect();
    Some(json!({ "decisions": decisions }))
}

pub fn any_denied(choices: &BTreeMap<String, String>) -> bool {
    choices.values().any(|status| status == "denied")
}

#[derive(Clone)]
struct SchemaField {
    key: String,
    label: String,
    description: Option<String>,
    optional: bool,
    secret: bool,
    kind: FieldKind,
}

#[derive(Clone)]
enum FieldKind {
    Text(&'static str),
    Decimal,
    Textarea,
    Select(Vec<(String, String)>),
    Radio(Vec<(String, String)>),
    Check,
    Json,
    Nested(Vec<SchemaField>),
}

fn schema_fields(plugin: &StorePlugin) -> Vec<SchemaField> {
    let Some(schema) = plugin.config_schema.as_object() else {
        return Vec::new();
    };
    let props = schema
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let required: BTreeSet<_> = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    let secrets: BTreeSet<_> = plugin.secret_keys.iter().cloned().collect();
    let internal: BTreeSet<_> = plugin.internal_keys.iter().cloned().collect();
    let mut fields: Vec<_> = props
        .into_iter()
        .filter(|(key, _)| !internal.contains(key))
        .map(|(key, spec)| {
            let secret = secrets.contains(&key);
            field_from_schema(
                key.clone(),
                spec,
                !required.contains(&key) && !secret,
                secret,
            )
        })
        .collect();
    fields.sort_by(|a, b| {
        let order = |field: &SchemaField| {
            plugin
                .config_schema
                .pointer(&format!("/properties/{}/x-ecom-order", field.key))
                .and_then(Value::as_i64)
                .unwrap_or(i64::MAX)
        };
        let group = |field: &SchemaField| {
            plugin
                .config_schema
                .pointer(&format!("/properties/{}/x-ecom-group", field.key))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        group(a)
            .cmp(&group(b))
            .then(order(a).cmp(&order(b)))
            .then(a.key.cmp(&b.key))
    });
    fields
}

fn field_from_schema(key: String, spec: Value, optional: bool, secret: bool) -> SchemaField {
    let spec = spec.as_object().cloned().unwrap_or_default();
    let title = spec
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&key)
        .to_owned();
    let label = if optional {
        format!("{title} {}", t("plugins.optional"))
    } else {
        title
    };
    let description = spec
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let format = spec.get("format").and_then(Value::as_str);
    let kind = if secret {
        FieldKind::Text("password")
    } else if spec.get("x-ecom-resource").is_some() {
        FieldKind::Text("text")
    } else if matches!(format, Some("decimal" | "money")) {
        FieldKind::Decimal
    } else if let Some(values) = enum_values(&spec) {
        if spec.get("x-ecom-widget").and_then(Value::as_str) == Some("radio") {
            FieldKind::Radio(values)
        } else {
            FieldKind::Select(values)
        }
    } else {
        match spec.get("type").and_then(Value::as_str).unwrap_or("string") {
            "boolean" => FieldKind::Check,
            "integer" | "number" => FieldKind::Text("number"),
            "object" => FieldKind::Nested(
                spec.get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .map(|(child, child_spec)| {
                        field_from_schema(format!("{key}.{child}"), child_spec.clone(), true, false)
                    })
                    .collect(),
            ),
            "string" => {
                let max = spec.get("maxLength").and_then(Value::as_u64).unwrap_or(0);
                if max > 200
                    || spec.get("x-ecom-widget").and_then(Value::as_str) == Some("textarea")
                {
                    FieldKind::Textarea
                } else {
                    FieldKind::Text(match format {
                        Some("date") => "date",
                        Some("date-time") => "datetime-local",
                        Some("email") => "email",
                        Some("uri") => "url",
                        _ => "text",
                    })
                }
            }
            _ => FieldKind::Json,
        }
    };
    SchemaField {
        key,
        label,
        description,
        optional,
        secret,
        kind,
    }
}

fn enum_values(spec: &Map<String, Value>) -> Option<Vec<(String, String)>> {
    if let Some(values) = spec.get("enum").and_then(Value::as_array) {
        return Some(
            values
                .iter()
                .filter_map(Value::as_str)
                .map(|value| (value.to_owned(), value.to_owned()))
                .collect(),
        );
    }
    let one_of = spec.get("oneOf")?.as_array()?;
    let values: Vec<_> = one_of
        .iter()
        .filter_map(|item| {
            let value = item.get("const")?.as_str()?;
            let label = item.get("title").and_then(Value::as_str).unwrap_or(value);
            Some((value.to_owned(), label.to_owned()))
        })
        .collect();
    (!values.is_empty()).then_some(values)
}

pub fn schema_request(
    plugin: &StorePlugin,
    values: &BTreeMap<String, String>,
    checks: &BTreeMap<String, bool>,
) -> Value {
    let mut config = Map::new();
    let mut secrets = Map::new();
    for field in schema_fields(plugin) {
        write_field(&field, values, checks, &mut config, &mut secrets);
    }
    let mut body = json!({ "config": config, "revision": plugin.revision });
    if !secrets.is_empty() {
        body["secrets"] = Value::Object(secrets);
    }
    body
}

fn write_field(
    field: &SchemaField,
    values: &BTreeMap<String, String>,
    checks: &BTreeMap<String, bool>,
    config: &mut Map<String, Value>,
    secrets: &mut Map<String, Value>,
) {
    match &field.kind {
        FieldKind::Nested(children) => {
            let mut nested = Map::new();
            let mut nested_secrets = Map::new();
            for child in children {
                write_field(child, values, checks, &mut nested, &mut nested_secrets);
            }
            config.insert(field.key.clone(), Value::Object(nested));
        }
        FieldKind::Check => {
            config.insert(
                field.key.clone(),
                json!(checks.get(&field.key).copied().unwrap_or(false)),
            );
        }
        _ => {
            let value = values.get(&field.key).cloned().unwrap_or_default();
            if field.secret {
                if !value.trim().is_empty() {
                    secrets.insert(field.key.clone(), json!(value));
                }
            } else if matches!(field.kind, FieldKind::Decimal) {
                if !value.is_empty() || !field.optional {
                    config.insert(field.key.clone(), json!(value));
                }
            } else if matches!(field.kind, FieldKind::Text("number")) {
                if let Ok(number) = value.parse::<i64>() {
                    config.insert(field.key.clone(), json!(number));
                } else if !value.is_empty() {
                    config.insert(field.key.clone(), json!(value));
                }
            } else if matches!(field.kind, FieldKind::Json) {
                if let Ok(parsed) = serde_json::from_str::<Value>(&value) {
                    config.insert(field.key.clone(), parsed);
                } else if !value.is_empty() {
                    config.insert(field.key.clone(), json!(value));
                }
            } else if !value.is_empty() || !field.optional {
                config.insert(field.key.clone(), json!(value));
            }
        }
    }
}

pub fn config_form(
    plugin: StorePlugin,
    writable: bool,
    busy: RwSignal<bool>,
    values: RwSignal<BTreeMap<String, String>>,
    checks: RwSignal<BTreeMap<String, bool>>,
    errors: RwSignal<Fields>,
) -> impl IntoView {
    let fields = schema_fields(&plugin);
    if fields.is_empty() {
        return view! {
            <EmptyState heading=t("plugins.config_empty") body=t("plugins.config_empty_body")/>
        }
        .into_any();
    }
    let stored = plugin.config.clone();
    view! {
        <p class="eu-label">{t("plugins.config_help")}</p>
        {fields
            .into_iter()
            .map(|field| schema_widget(field, stored.clone(), writable, busy, values, checks, errors))
            .collect_view()}
    }
    .into_any()
}

fn schema_widget(
    field: SchemaField,
    stored: Value,
    writable: bool,
    busy: RwSignal<bool>,
    values: RwSignal<BTreeMap<String, String>>,
    checks: RwSignal<BTreeMap<String, bool>>,
    errors: RwSignal<Fields>,
) -> AnyView {
    let key = field.key.clone();
    let current = stored.get(&field.key).cloned().unwrap_or(Value::Null);
    let off = Signal::derive(move || busy.get() || !writable);
    if field.secret {
        let masked = current.as_str() == Some("********");
        values.update(|map| {
            map.entry(key.clone()).or_default();
        });
        let input = field_signal(values, &key);
        let key_input = key.clone();
        return view! {
            <div class="stack tight" on:input=move |event| {
                let next = event_target_value(&event);
                values.update(|map| {
                    map.insert(key_input.clone(), next);
                });
            }>
                {if writable {
                    view! {
                        <TextField
                            id=format!("plugin-{key}")
                            label=field.label.clone()
                            value=input
                            kind="password"
                            autocomplete="new-password"
                            disabled=busy
                            error=error_for(errors, key.clone())
                        />
                    }
                    .into_any()
                } else {
                    view! { <p>{if masked { "********" } else { t("plugins.secret_missing") }}</p> }.into_any()
                }}
                {writable.then(|| view! { <p class="eu-label">{if masked { t("plugins.secret_kept") } else { t("plugins.secret_missing") }}</p> })}
                {field.description.clone().map(|text| view! { <p class="eu-label">{text}</p> })}
            </div>
        }
        .into_any();
    }
    match field.kind {
        FieldKind::Check => {
            checks.update(|map| {
                map.entry(key.clone())
                    .or_insert(current.as_bool().unwrap_or(false));
            });
            let flag = RwSignal::new(checks.with_untracked(|map| map.get(&key).copied().unwrap_or(false)));
            let key_change = key.clone();
            view! {
                <div on:change=move |event| {
                    let on = event_target_checked(&event);
                    flag.set(on);
                    checks.update(|map| {
                        map.insert(key_change.clone(), on);
                    });
                }>
                    <Checkbox
                        legend=field.label.clone()
                        label=field.label
                        value=flag
                        disabled=off
                    />
                </div>
            }
            .into_any()
        }
        FieldKind::Radio(options) => {
            values.update(|map| {
                map.entry(key.clone())
                    .or_insert_with(|| current.as_str().unwrap_or("").to_owned());
            });
            let choice = field_signal(values, &key);
            let key_change = key.clone();
            view! {
                <div on:change=move |event| {
                    let next = event_target_value(&event);
                    choice.set(next.clone());
                    values.update(|map| {
                        map.insert(key_change.clone(), next);
                    });
                }>
                    <Choices
                        name=format!("plugin-{key}")
                        legend=field.label
                        value=choice
                        choices=options
                        disabled=off
                        error=error_for(errors, key)
                    />
                </div>
            }
            .into_any()
        }
        FieldKind::Select(options) => {
            values.update(|map| {
                map.entry(key.clone())
                    .or_insert_with(|| current.as_str().unwrap_or("").to_owned());
            });
            let choice = field_signal(values, &key);
            let key_change = key.clone();
            view! {
                <div on:change=move |event| {
                    let next = event_target_value(&event);
                    choice.set(next.clone());
                    values.update(|map| {
                        map.insert(key_change.clone(), next);
                    });
                }>
                    <Select
                        id=format!("plugin-{key}")
                        label=field.label
                        value=choice
                        options=Signal::from(options)
                        blank=""
                        disabled=off
                        error=error_for(errors, key)
                    />
                </div>
            }
            .into_any()
        }
        FieldKind::Textarea | FieldKind::Json => {
            let initial = match current {
                Value::String(text) => text,
                Value::Null => String::new(),
                other => other.to_string(),
            };
            values.update(|map| {
                map.entry(key.clone()).or_insert(initial);
            });
            let key_input = key.clone();
            view! {
                <Field id=format!("plugin-{key}") label=field.label.clone() error=error_for(errors, key.clone())>
                    <textarea
                        class="eu-input"
                        id=format!("plugin-{key}")
                        disabled=move || off.get()
                        prop:value=move || values.with(|map| map.get(&key).cloned().unwrap_or_default())
                        on:input=move |event| {
                            let next = event_target_value(&event);
                            values.update(|map| {
                                map.insert(key_input.clone(), next);
                            });
                        }
                    ></textarea>
                </Field>
            }
            .into_any()
        }
        FieldKind::Decimal | FieldKind::Text(_) => {
            let kind = match field.kind {
                FieldKind::Text(kind) => kind,
                _ => "text",
            };
            let initial = match current {
                Value::String(text) => text,
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                _ => String::new(),
            };
            values.update(|map| {
                map.entry(key.clone()).or_insert(initial);
            });
            let input = field_signal(values, &key);
            let key_input = key.clone();
            view! {
                <div on:input=move |event| {
                    let next = event_target_value(&event);
                    input.set(next.clone());
                    values.update(|map| {
                        map.insert(key_input.clone(), next);
                    });
                }>
                    <TextField
                        id=format!("plugin-{key}")
                        label=field.label
                        value=input
                        kind=kind
                        disabled=off
                        error=error_for(errors, key)
                    />
                </div>
            }
            .into_any()
        }
        FieldKind::Nested(children) => view! {
            <fieldset class="plain">
                <legend class="small">{field.label}</legend>
                {children
                    .into_iter()
                    .map(|child| schema_widget(child, stored.get(&field.key).cloned().unwrap_or(Value::Null), writable, busy, values, checks, errors))
                    .collect_view()}
            </fieldset>
        }
        .into_any(),
    }
}

fn field_signal(values: RwSignal<BTreeMap<String, String>>, key: &str) -> RwSignal<String> {
    RwSignal::new(values.with_untracked(|map| map.get(key).cloned().unwrap_or_default()))
}

/// Schema widgets for a declarative plugin form.
pub fn declarative_form(
    schema: Value,
    writable: bool,
    busy: RwSignal<bool>,
    values: RwSignal<BTreeMap<String, String>>,
    checks: RwSignal<BTreeMap<String, bool>>,
    errors: RwSignal<Fields>,
) -> impl IntoView {
    let plugin = StorePlugin {
        plugin: String::new(),
        name: String::new(),
        version: String::new(),
        version_status: String::new(),
        status: String::new(),
        active_version: String::new(),
        standby_version: None,
        capabilities: Vec::new(),
        config: Value::Object(Default::default()),
        revision: 0,
        secret_keys: Vec::new(),
        internal_keys: Vec::new(),
        config_schema: schema,
    };
    config_form(plugin, writable, busy, values, checks, errors)
}

/// Request body for a declarative plugin form. An empty object is refused by the caller.
pub fn declarative_body(
    schema: &Value,
    values: &BTreeMap<String, String>,
    checks: &BTreeMap<String, bool>,
) -> Value {
    let plugin = StorePlugin {
        plugin: String::new(),
        name: String::new(),
        version: String::new(),
        version_status: String::new(),
        status: String::new(),
        active_version: String::new(),
        standby_version: None,
        capabilities: Vec::new(),
        config: Value::Null,
        revision: 0,
        secret_keys: Vec::new(),
        internal_keys: Vec::new(),
        config_schema: schema.clone(),
    };
    schema_request(&plugin, values, checks)["config"].clone()
}

pub fn detail_view(plugin: StorePlugin, writable: bool) -> impl IntoView {
    let requested = plugin
        .capabilities
        .iter()
        .any(|row| row.status == "requested");
    let choices = RwSignal::new(BTreeMap::<String, String>::new());
    let busy = RwSignal::new(false);
    let values = RwSignal::new(BTreeMap::<String, String>::new());
    let checks = RwSignal::new(BTreeMap::<String, bool>::new());
    let errors = RwSignal::new(Fields::new());
    let can_enable = enable_allowed(&plugin) && plugin.status == "disabled";
    let enable_ok = enable_allowed(&plugin);
    let has_schema = !schema_fields(&plugin).is_empty();
    let standby = plugin.standby_version.clone();
    let name = plugin.name.clone();
    let id = plugin.plugin.clone();
    let version = plugin.version.clone();
    let version_status = plugin.version_status.clone();
    let status = plugin.status.clone();
    let active_version = plugin.active_version.clone();
    let caps = plugin.clone();
    let config_plugin = plugin.clone();
    view! {
        <header class="page-header"><h1>{name}</h1></header>
        <Copyable value=id label=t("plugins.col_plugin")/>
        <p>{badge(&version_status)} " " {badge(&status)}</p>
        <Card title=t("plugins.install_state")>
            <p>{t("plugins.col_version")} " " {version}</p>
            <p>{t("plugins.col_version_status")} " " {status_key(&version_status)}</p>
            <p>{t("plugins.active_version")} " " {active_version}</p>
            {standby.map(|standby| view! { <p>{t("plugins.standby_version")} " " {standby}</p> })}
            <p class="eu-label">{t("plugins.install_help")}</p>
        </Card>
        <Card title=t("plugins.capabilities")>
            <p class="eu-label">{t("plugins.capability_scope")}</p>
            {requested.then(|| view! { <p>{t("plugins.first_waiting")}</p> })}
            {capability_rows(&caps, writable, choices)}
            {(writable && requested).then(|| view! {
                <Button disabled=Signal::derive(move || busy.get())>{t("plugins.save_capabilities")}</Button>
            })}
        </Card>
        <Card title=t("plugins.enablement")>
            {badge(&status)}
            {(!enable_ok).then(|| view! { <p>{t("plugins.enable_blocked")}</p> })}
            {(status == "needs_config").then(|| view! { <p>{t("plugins.needs_config")}</p> })}
            {(status == "suspended").then(|| view! { <p>{t("plugins.suspended")}</p> })}
            {(writable && can_enable).then(|| view! {
                <Button variant=if requested { ButtonVariant::Outline } else { ButtonVariant::Default }>{t("plugins.enable")}</Button>
            })}
            {(writable && status != "disabled").then(|| view! {
                <Button variant=ButtonVariant::Destructive>{t("plugins.disable")}</Button>
            })}
        </Card>
        {has_schema.then({
            move || view! {
            <Card title=t("plugins.config")>
                {config_form(config_plugin.clone(), writable, busy, values, checks, errors)}
                {writable.then(|| view! {
                    <Button variant=if requested { ButtonVariant::Outline } else { ButtonVariant::Default }>{t("plugins.save_settings")}</Button>
                })}
            </Card>
            }
        })}
    }
}

pub fn plugins_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let href = {
        let tenant = tenant.clone();
        move |path: &str| tenant.href(path)
    };
    let list = load_with(tenant.api.clone(), |api| async move { plugins(&api).await });
    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("plugins.title")/>
            <p class="eu-label">{t("plugins.install_help")}</p>
            {list.view_as(Some(5), t("plugins.loading"), t("plugins.error"), move |rows: Vec<StorePlugin>| {
                if rows.is_empty() {
                    return view! { <EmptyState heading=t("plugins.empty") body=t("plugins.empty_body")/> }.into_any();
                }
                plugin_rows(rows, &href).into_any()
            })}
        </div>
    }
}

pub fn plugin_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let id = ctx.id.clone().unwrap_or_default();
    let api = StoredValue::new(tenant.api.clone());
    let record = load_with(tenant.api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move { plugin(&api, &id).await }
        }
    });
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let confirm_deny = RwSignal::new(false);
    let confirm_disable = RwSignal::new(false);
    let choices = RwSignal::new(BTreeMap::<String, String>::new());
    let values = RwSignal::new(BTreeMap::<String, String>::new());
    let checks = RwSignal::new(BTreeMap::<String, bool>::new());
    let errors = RwSignal::new(Fields::new());
    view! {
        <div class="stack page">
            <a href=tenant.href(PAGE) class="back">{t("plugins.back")}</a>
            <Banner message=notice tone="success"/>
            <Banner message=error/>
            {record.record_as(t("plugins.detail_loading"), t("plugins.detail_error"), move |plugin: StorePlugin| {
                detail_page(plugin, writable, api, record, busy, notice, error, confirm_deny, confirm_disable, choices, values, checks, errors)
            })}
        </div>
    }
}

fn detail_page(
    plugin: StorePlugin,
    writable: bool,
    api: StoredValue<StoreClient>,
    record: Load<StorePlugin>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    confirm_deny: RwSignal<bool>,
    confirm_disable: RwSignal<bool>,
    choices: RwSignal<BTreeMap<String, String>>,
    values: RwSignal<BTreeMap<String, String>>,
    checks: RwSignal<BTreeMap<String, bool>>,
    errors: RwSignal<Fields>,
) -> AnyView {
    let requested = plugin
        .capabilities
        .iter()
        .any(|row| row.status == "requested");
    let save_caps = {
        let plugin = plugin.clone();
        move |_| {
            if !decisions_ready(&plugin, &choices.get_untracked()) {
                error.set(Some(t("plugins.undecided").into()));
                return;
            }
            if any_denied(&choices.get_untracked()) {
                confirm_deny.set(true);
            } else {
                post_capabilities(plugin.clone(), api, record, busy, notice, error, choices);
            }
        }
    };
    let enable = {
        let plugin = plugin.clone();
        move |_| {
            if !enable_allowed(&plugin) {
                error.set(Some(t("plugins.enable_blocked").into()));
                return;
            }
            let body = schema_request(&plugin, &values.get_untracked(), &checks.get_untracked());
            write_plugin(
                api,
                record,
                busy,
                notice,
                error,
                Call::new(
                    "POST",
                    format!("/store_plugins/{}/enable", encode(&plugin.plugin)),
                    Some(body),
                ),
                t("plugins.enabled"),
            );
        }
    };
    let disable = {
        let plugin = plugin.clone();
        move || {
            write_plugin(
                api,
                record,
                busy,
                notice,
                error,
                Call::new(
                    "POST",
                    format!("/store_plugins/{}/disable", encode(&plugin.plugin)),
                    Some(json!({})),
                ),
                t("plugins.disabled"),
            );
        }
    };
    let save_config = {
        let plugin = plugin.clone();
        move |_| {
            let body = schema_request(&plugin, &values.get_untracked(), &checks.get_untracked());
            write_plugin(
                api,
                record,
                busy,
                notice,
                error,
                Call::new(
                    "PATCH",
                    format!("/store_plugins/{}/config", encode(&plugin.plugin)),
                    Some(body),
                ),
                t("plugins.saved_settings"),
            );
        }
    };
    let can_enable = enable_allowed(&plugin) && plugin.status == "disabled";
    let enable_ok = enable_allowed(&plugin);
    let has_schema = !schema_fields(&plugin).is_empty();
    let standby = plugin.standby_version.clone();
    let name = plugin.name.clone();
    let id = plugin.plugin.clone();
    let version = plugin.version.clone();
    let version_status = plugin.version_status.clone();
    let status = plugin.status.clone();
    let active_version = plugin.active_version.clone();
    let caps = plugin.clone();
    let config_plugin = plugin.clone();
    let confirm_plugin = plugin.clone();
    view! {
        <header class="page-header"><h1>{name}</h1></header>
        <Copyable value=id label=t("plugins.col_plugin")/>
        <p>{badge(&version_status)} " " {badge(&status)}</p>
        <Card title=t("plugins.install_state")>
            <p>{t("plugins.col_version")} " " {version}</p>
            <p>{t("plugins.col_version_status")} " " {status_key(&version_status)}</p>
            <p>{t("plugins.active_version")} " " {active_version}</p>
            {standby.map(|standby| view! { <p>{t("plugins.standby_version")} " " {standby}</p> })}
            <p class="eu-label">{t("plugins.install_help")}</p>
        </Card>
        <Card title=t("plugins.capabilities")>
            <p class="eu-label">{t("plugins.capability_scope")}</p>
            {requested.then(|| view! { <p>{t("plugins.first_waiting")}</p> })}
            {capability_rows(&caps, writable, choices)}
            {(writable && requested).then(|| view! {
                <Button disabled=Signal::derive(move || busy.get()) loading=busy on_click=Callback::new(save_caps.clone())>
                    {move || if busy.get() { t("plugins.saving_capabilities") } else { t("plugins.save_capabilities") }}
                </Button>
            })}
        </Card>
        <Card title=t("plugins.enablement")>
            {badge(&status)}
            {(!enable_ok).then(|| view! { <p>{t("plugins.enable_blocked")}</p> })}
            {(status == "needs_config").then(|| view! { <p>{t("plugins.needs_config")}</p> })}
            {(status == "suspended").then(|| view! { <p>{t("plugins.suspended")}</p> })}
            {(writable && can_enable).then(|| view! {
                <Button
                    variant=if requested { ButtonVariant::Outline } else { ButtonVariant::Default }
                    disabled=Signal::derive(move || busy.get() || !enable_ok)
                    loading=busy
                    on_click=Callback::new(enable.clone())
                >
                    {move || if busy.get() { t("plugins.enabling") } else { t("plugins.enable") }}
                </Button>
            })}
            {(writable && status != "disabled").then(|| view! {
                <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| confirm_disable.set(true))>
                    {t("plugins.disable")}
                </Button>
            })}
        </Card>
        {has_schema.then(|| {
            view! {
                <Card title=t("plugins.config")>
                    {config_form(config_plugin.clone(), writable, busy, values, checks, errors)}
                    {writable.then(|| view! {
                        <Button
                            variant=if requested { ButtonVariant::Outline } else { ButtonVariant::Default }
                            disabled=busy
                            loading=busy
                            on_click=Callback::new(save_config.clone())
                        >
                            {move || if busy.get() { t("plugins.saving_settings") } else { t("plugins.save_settings") }}
                        </Button>
                    })}
                </Card>
            }
        })}
        <ConfirmDialog
            open=confirm_deny
            title=t("plugins.save_capabilities")
            message=t("plugins.deny_confirm")
            confirm_label=t("plugins.save_capabilities")
            dismiss_label=t("plugins.keep_editing")
            destructive=true
            on_confirm=Callback::new({
                let plugin = confirm_plugin.clone();
                move |()| post_capabilities(plugin.clone(), api, record, busy, notice, error, choices)
            })
        />
        <ConfirmDialog
            open=confirm_disable
            title=t("plugins.disable")
            message=t("plugins.disable_confirm")
            confirm_label=t("plugins.disable")
            dismiss_label=t("plugins.keep_on")
            destructive=true
            on_confirm=Callback::new(move |()| disable())
        />
    }
    .into_any()
}

fn post_capabilities(
    plugin: StorePlugin,
    api: StoredValue<StoreClient>,
    record: Load<StorePlugin>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    choices: RwSignal<BTreeMap<String, String>>,
) {
    let Some(body) = capability_body(&plugin, &choices.get_untracked()) else {
        error.set(Some(t("plugins.undecided").into()));
        return;
    };
    write_plugin(
        api,
        record,
        busy,
        notice,
        error,
        Call::new(
            "POST",
            format!("/store_plugins/{}/capabilities", encode(&plugin.plugin)),
            Some(body),
        ),
        t("plugins.saved_capabilities"),
    );
}

fn write_plugin(
    api: StoredValue<StoreClient>,
    record: Load<StorePlugin>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    call: Call,
    done: &'static str,
) {
    if busy.get_untracked() {
        return;
    }
    busy.set(true);
    error.set(None);
    spawn_write(async move {
        match call.send::<StorePlugin>(&api.get_value()).await {
            Ok(_) => {
                notice.set(Some(done.into()));
                record.reload();
            }
            Err(err) => error.set(Some(plugin_error(&err, t("common.save_error"), &[]))),
        }
        busy.set(false);
    });
}
