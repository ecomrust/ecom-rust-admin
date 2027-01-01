//! The payment method list and its create and edit form.

use std::collections::BTreeMap;

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, encode, optional};
use crate::inventory::{invalid, saved};
use crate::locale::{items, t};
use crate::products::{header_action, load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, Checkbox, CopyButton, EmptyState, Fields, Header, LinkButton, Load,
    Select, error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/payments";
const METHODS: &str = "/payment_methods";
// The provider issues this secret only once the webhook URL exists.
const WEBHOOK_SECRET: &str = "webhook_secret";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Provider {
    pub provider: String,
    pub label: String,
    #[serde(default)]
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub provider: String,
    pub active: bool,
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    pub webhook_url: Option<String>,
    /// The provider's label, filled in by [`methods`].
    #[serde(skip)]
    pub label: String,
}

impl Method {
    fn status(&self) -> &'static str {
        if self.active { "active" } else { "disabled" }
    }
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_settings")
}

pub async fn providers(api: &StoreClient) -> Result<Vec<Provider>, ClientError> {
    api::list(api, "/payment_providers").await
}

fn provider_label(providers: &[Provider], provider: &str) -> String {
    providers
        .iter()
        .find(|p| p.provider == provider)
        .map_or_else(|| provider.to_owned(), |p| p.label.clone())
}

pub async fn methods(api: &StoreClient) -> Result<Vec<Method>, ClientError> {
    let mut list: Vec<Method> = api::list(api, METHODS).await?;
    if !list.is_empty() {
        let providers = providers(api).await?;
        for method in &mut list {
            method.label = provider_label(&providers, &method.provider);
        }
    }
    Ok(list)
}

pub async fn method(api: &StoreClient, id: &str) -> Result<(Method, Vec<Provider>), ClientError> {
    let mut method: Method = api.get(&format!("{METHODS}/{}", encode(id))).await?;
    let providers = providers(api).await?;
    method.label = provider_label(&providers, &method.provider);
    Ok((method, providers))
}

fn secret_label(key: &str) -> String {
    match key {
        "secret_key" => t("payments.secret_key").into(),
        WEBHOOK_SECRET => t("payments.webhook_secret").into(),
        other => other.into(),
    }
}

pub fn payment_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("payment_method_in_use", t("error.payment_method_in_use")),
        ("unknown_provider", t("error.unknown_provider")),
    ];
    known_error(err, &known, banner, shown)
}

pub async fn delete(api: &StoreClient, id: &str) -> Result<(), String> {
    Call::new("DELETE", format!("{METHODS}/{}", encode(id)), None)
        .send::<Value>(api)
        .await
        .map(drop)
        .map_err(|err| payment_error(&err, t("payments.delete_error"), &[]))
}

#[derive(Clone, Copy)]
pub struct MethodForm {
    pub provider: RwSignal<String>,
    pub name: RwSignal<String>,
    pub description: RwSignal<String>,
    pub active: RwSignal<bool>,
    /// One empty input per secret any provider declares. Stored secrets never fill these.
    pub secrets: StoredValue<BTreeMap<String, RwSignal<String>>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    providers: StoredValue<Vec<Provider>>,
    editing: StoredValue<Option<Method>>,
}

impl MethodForm {
    pub fn new(providers: Vec<Provider>, method: Option<&Method>) -> Self {
        let mut secrets = BTreeMap::new();
        for key in providers.iter().flat_map(|p| &p.secrets) {
            secrets
                .entry(key.clone())
                .or_insert_with(|| RwSignal::new(String::new()));
        }
        let provider = match (method, providers.as_slice()) {
            (Some(method), _) => method.provider.clone(),
            (None, [only]) => only.provider.clone(),
            (None, _) => String::new(),
        };
        Self {
            provider: RwSignal::new(provider),
            name: RwSignal::new(method.map(|m| m.name.clone()).unwrap_or_default()),
            description: RwSignal::new(
                method
                    .and_then(|m| m.description.clone())
                    .unwrap_or_default(),
            ),
            active: RwSignal::new(method.is_none_or(|m| m.active)),
            secrets: StoredValue::new(secrets),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            providers: StoredValue::new(providers),
            editing: StoredValue::new(method.cloned()),
        }
    }

    pub fn secret(self, key: &str) -> Option<RwSignal<String>> {
        self.secrets.with_value(|s| s.get(key).copied())
    }

    fn declared(self, provider: &str) -> Vec<String> {
        self.providers.with_value(|list| {
            list.iter()
                .find(|p| p.provider == provider)
                .map(|p| p.secrets.clone())
                .unwrap_or_default()
        })
    }

    pub fn call(self) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let editing = self.editing.get_value();
        let provider = self.provider.get_untracked();
        let name = self.name.get_untracked().trim().to_owned();
        let description = self.description.get_untracked().trim().to_owned();
        let mut found = Fields::new();
        if editing.is_none()
            && !self
                .providers
                .with_value(|list| list.iter().any(|p| p.provider == provider))
        {
            found.insert("provider".into(), t("payments.provider_invalid").into());
        }
        if name.is_empty() || name.chars().count() > 100 {
            found.insert("name".into(), t("payments.name_invalid").into());
        }
        if description.chars().count() > 500 {
            found.insert(
                "description".into(),
                t("payments.description_invalid").into(),
            );
        }
        let mut secrets = BTreeMap::new();
        for key in self.declared(&provider) {
            let Some(input) = self.secret(&key) else {
                continue;
            };
            let value = input.get_untracked().trim().to_owned();
            if value.is_empty() {
                if editing.is_none() && key != WEBHOOK_SECRET {
                    found.insert(key, t("payments.secret_required").into());
                }
            } else if value.len() > 1024
                || value.chars().any(|c| c.is_control() || c.is_whitespace())
            {
                found.insert(key, t("payments.secret_invalid").into());
            } else {
                secrets.insert(key, value);
            }
        }
        if invalid(self.errors, self.error, found, t("payments.save_error")) {
            return None;
        }
        let mut body = json!({
            "name": name,
            "description": optional(&description),
            "active": self.active.get_untracked(),
        });
        if !secrets.is_empty() {
            body["secrets"] = json!(secrets);
        }
        Some(match editing {
            Some(method) => Call::new(
                "PATCH",
                format!("{METHODS}/{}", encode(&method.id)),
                Some(body),
            ),
            None => {
                body["provider"] = json!(provider);
                Call::new("POST", METHODS, Some(body))
            }
        })
    }

    pub async fn submit(self, api: &StoreClient) -> Option<Method> {
        let call = self.call()?;
        let declared = self.declared(&self.provider.get_untracked());
        match call.send::<Method>(api).await {
            Ok(method) => {
                self.secrets.try_with_value(|s| {
                    for input in s.values() {
                        input.try_set(String::new());
                    }
                });
                Some(method)
            }
            Err(err) => {
                let mut fields = field_errors(&err);
                let mut shown = vec!["provider", "name", "description"];
                if err.code() == "unknown_provider" {
                    fields.insert("provider".into(), t("error.unknown_provider").into());
                }
                // The kernel reports every secret under `secrets`, naming the key first.
                let named = fields.get("secrets").and_then(|message| {
                    declared
                        .iter()
                        .find(|key| message.starts_with(&format!("{key} ")))
                        .cloned()
                });
                if let Some(key) = named {
                    let message = fields.remove("secrets").unwrap_or_default();
                    fields.insert(key, message);
                    shown.push("secrets");
                }
                self.errors.try_set(fields);
                self.error
                    .try_set(Some(payment_error(&err, t("payments.save_error"), &shown)));
                None
            }
        }
    }

    fn secret_fields(self, busy: RwSignal<bool>) -> impl IntoView + use<> {
        move || {
            let editing = self.editing.get_value();
            self.declared(&self.provider.get())
                .into_iter()
                .filter_map(|key| {
                    let input = self.secret(&key)?;
                    let mut label = secret_label(&key);
                    let help = match &editing {
                        Some(method) if method.secrets.contains_key(&key) => {
                            Some(t("payments.secret_kept"))
                        }
                        Some(_) => Some(t("payments.secret_missing")),
                        None if key == WEBHOOK_SECRET => {
                            label = format!("{label} {}", t("payments.optional"));
                            Some(t("payments.webhook_later"))
                        }
                        None => None,
                    };
                    Some(view! {
                        <div class="stack tight">
                            <TextField
                                id=format!("payment-{key}")
                                label=label
                                value=input
                                kind="password"
                                autocomplete="new-password"
                                disabled=busy
                                error=error_for(self.errors, key)
                            />
                            {help.map(|help| view! { <p class="eu-label">{help}</p> })}
                        </div>
                    })
                })
                .collect_view()
        }
    }

    pub fn fields(self, busy: RwSignal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        let editing = self.editing.get_value();
        let provider = match &editing {
            Some(method) => view! {
                <div class="eu-field">
                    <span class="eu-label">{t("payments.provider")}</span>
                    <p class="breakable">{method.label.clone()}</p>
                </div>
            }
            .into_any(),
            None => {
                let options: Vec<_> = self.providers.with_value(|list| {
                    list.iter()
                        .map(|p| (p.provider.clone(), p.label.clone()))
                        .collect()
                });
                view! {
                    <Select
                        id="payment-provider"
                        label=t("payments.provider")
                        value=self.provider
                        options=options
                        blank=t("payments.choose_provider")
                        disabled=busy
                        error=err("provider")
                    />
                }
                .into_any()
            }
        };
        let creating = editing.is_none();
        view! {
            <Banner message=self.error/>
            <Show when=move || creating && self.name.with(String::is_empty)>
                <p class="eu-label">{t("payments.help")}</p>
            </Show>
            <div class="pair">
                {provider}
                <TextField id="payment-name" label=t("payments.name") value=self.name disabled=busy error=err("name")/>
            </div>
            <TextField id="payment-description" label=t("payments.description") value=self.description disabled=busy error=err("description")/>
            {editing.as_ref().and_then(webhook)}
            {self.secret_fields(busy)}
            <Checkbox legend=t("card.status") label=t("payments.active") value=self.active disabled=busy/>
        }
    }
}

fn webhook(method: &Method) -> Option<impl IntoView + use<>> {
    let url = method.webhook_url.clone()?;
    Some(view! {
        <div class="eu-field">
            <span class="eu-label">{t("payments.webhook_url")}</span>
            <div class="actions start">
                <span class="breakable" id="payment-webhook-url">{url.clone()}</span>
                <CopyButton value=url label=t("payments.copy_url")/>
            </div>
        </div>
    })
}

/// The read-only values of a payment method.
pub fn method_details(method: &Method) -> impl IntoView + use<> {
    let row = |label: &'static str, value: AnyView| {
        view! { <div><dt class="eu-label">{label}</dt><dd class="breakable">{value}</dd></div> }
    };
    view! {
        <dl class="totals">
            {row(t("col.name"), method.name.clone().into_any())}
            {row(t("payments.provider"), method.label.clone().into_any())}
            {method.description.clone().map(|d| row(t("payments.description_label"), d.into_any()))}
            {row(t("col.status"), view! { <Badge status=method.status()/> }.into_any())}
        </dl>
        {webhook(method)}
    }
}

pub fn method_rows(rows: Vec<Method>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|method| {
            let link = href(&format!("{PAGE}?edit={}", encode(&method.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{method.name.clone()}</a></td>
                    <td><span class="clamp">{method.label.clone()}</span></td>
                    <td><Badge status=method.status()/></td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=vec![t("col.name"), t("payments.provider"), t("col.status")]>{body}</Table> }
}

#[derive(Clone, PartialEq)]
enum Panel {
    New,
    Edit(String),
}

#[derive(Clone, Copy)]
struct Payments {
    api: StoredValue<StoreClient>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    list: Load<Vec<Method>>,
    panel: Memo<Option<Panel>>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    /// The panel a finished write opens, which keeps that write's notice.
    opened: StoredValue<Option<Panel>>,
    writable: bool,
}

impl Payments {
    fn href(self, path: &str) -> String {
        self.store.with_value(|s| store_href(s, path))
    }

    fn go(self, panel: Option<Panel>) {
        let href = match &panel {
            Some(Panel::Edit(id)) => self.href(&format!("{PAGE}?edit={}", encode(id))),
            _ => self.href(PAGE),
        };
        self.opened.set_value(panel);
        self.nav.with_value(|ctx| ctx.navigate(href));
    }

    fn close_button(self) -> impl IntoView {
        view! {
            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.go(None))>
                {t("common.close_form")}
            </Button>
        }
    }

    /// Runs one write at a time. A successful write names the panel to show next.
    fn run(self, done: String, write: impl Future<Output = Option<Option<Panel>>> + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.notice.set(None);
        let current = self.panel.get_untracked();
        spawn_write(async move {
            let next = write.await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            if let Some(next) = next {
                self.notice.set(Some(done));
                self.list.reload();
                if self.panel.get_untracked() == current {
                    self.go(next);
                }
            }
        });
    }

    fn form(self, providers: Vec<Provider>, method: Option<Method>) -> AnyView {
        if !self.writable {
            let Some(method) = method else {
                return ().into_any();
            };
            return view! {
                {method_details(&method)}
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        if method.is_none() && providers.is_empty() {
            return view! {
                <p class="muted">{t("payments.help")}</p>
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        let id = StoredValue::new(method.as_ref().map(|m| m.id.clone()));
        let editing = method.is_some();
        let form = MethodForm::new(providers, method.as_ref());
        let busy = self.busy;
        let deleting = RwSignal::new(false);
        let saving = Signal::derive(move || busy.get() && !deleting.get());
        let confirm = RwSignal::new(false);
        let delete_error = RwSignal::new(None::<String>);
        let (label, pending) = if editing {
            (t("payments.save"), t("payments.saving"))
        } else {
            (t("payments.add"), t("payments.adding"))
        };
        let on_delete = Callback::new(move |()| {
            let Some(id) = id.get_value() else { return };
            if busy.get_untracked() {
                return;
            }
            deleting.set(true);
            let api = self.api.get_value();
            self.run(t("payments.deleted").into(), async move {
                form.error.set(None);
                delete_error.set(None);
                let result = delete(&api, &id).await;
                deleting.try_set(false);
                match result {
                    Ok(()) => Some(None),
                    Err(message) => {
                        delete_error.try_set(Some(message));
                        None
                    }
                }
            });
        });
        view! {
            <form
                class="stack"
                aria-label=label
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    let api = self.api.get_value();
                    self.run(saved(t("payments.record")), async move {
                        delete_error.set(None);
                        let method = form.submit(&api).await?;
                        // A new webhook URL is shown right away so its signing secret can follow.
                        Some((!editing && method.webhook_url.is_some()).then_some(Panel::Edit(method.id)))
                    });
                }
            >
                {form.fields(busy)}
                <div class="actions">
                    {self.close_button()}
                    <Button submit=true disabled=busy loading=saving>
                        {move || if saving.get() { pending } else { label }}
                    </Button>
                </div>
            </form>
            {editing.then(|| view! {
                <div class="stack divider">
                    <Banner message=delete_error/>
                    <div>
                    <Button variant=ButtonVariant::Destructive disabled=busy loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                        {t("payments.delete")}
                    </Button>
                    </div>
                </div>
                <ConfirmDialog
                    open=confirm
                    title=t("payments.delete")
                    message=t("payments.delete_confirm")
                    confirm_label=t("payments.delete")
                    dismiss_label=t("payments.keep")
                    destructive=true
                    on_confirm=on_delete
                />
            })}
        }
        .into_any()
    }

    fn panel_view(self, panel: Panel) -> AnyView {
        match panel {
            Panel::New => {
                let setup = load_with(
                    self.api.get_value(),
                    |api| async move { providers(&api).await },
                );
                view! {
                    <Card title=t("payments.add")>
                        {setup.view_as(None, t("payments.providers_loading"), t("payments.providers_error"), move |list: Vec<Provider>| self.form(list, None))}
                        <Show when=move || !setup.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
            Panel::Edit(id) => {
                let record = load_with(self.api.get_value(), move |api| {
                    let id = id.clone();
                    async move { method(&api, &id).await }
                });
                let title = if self.writable {
                    t("payments.edit")
                } else {
                    t("payments.record")
                };
                view! {
                    <Card title=title>
                        {record.record_as(t("payments.providers_loading"), t("payments.load_error"), move |(method, list): (Method, Vec<Provider>)| self.form(list, Some(method)))}
                        <Show when=move || !record.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
        }
    }
}

pub fn payments_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let query = use_query_map();
    let panel = Memo::new(move |_| {
        query.with(|q| match q.get("edit").filter(|id| !id.is_empty()) {
            Some(id) => Some(Panel::Edit(id)),
            None => (writable && q.get("new").is_some()).then_some(Panel::New),
        })
    });
    let page = Payments {
        api: StoredValue::new(tenant.api.clone()),
        nav: StoredValue::new(ctx),
        store: StoredValue::new(tenant.api.store_id().to_owned()),
        list: load_with(tenant.api.clone(), |api| async move { methods(&api).await }),
        panel,
        busy: RwSignal::new(false),
        notice: RwSignal::new(None),
        opened: StoredValue::new(None),
        writable,
    };
    Effect::new(move |_| {
        let now = panel.get();
        let kept = page.opened.get_value();
        page.opened.set_value(None);
        if now.is_some() && now != kept {
            page.notice.set(None);
        }
    });
    let href = move |path: &str| page.href(path);
    let closed = move || panel.with(Option::is_none);
    let add =
        move || view! { <LinkButton href=href(&format!("{PAGE}?new")) label=t("payments.add")/> };
    let shown = header_action(page.list, writable);
    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("payments.title")>
                {move || (closed() && shown.get()).then(add)}
            </Header>
            <Banner message=page.notice tone="success"/>
            {move || panel.get().map(|panel| page.panel_view(panel))}
            {page.list.view_as(Some(3), t("payments.loading"), t("payments.error"), move |rows: Vec<Method>| {
                if rows.is_empty() {
                    return view! {
                        <EmptyState heading=t("payments.empty") body=t("payments.empty_body")>
                            {move || (writable && closed()).then(add)}
                        </EmptyState>
                    }
                    .into_any();
                }
                view! {
                    <p class="eu-label">{items(rows.len())}</p>
                    {method_rows(rows, &href)}
                }
                .into_any()
            })}
        </div>
    }
}
