//! The webhook list, the webhook detail page, and the one-time signing secret.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::{self, Call, Page, encode, optional, page_path};
use crate::inventory::{focus_later, invalid, list_action, saved};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::transfers::take_flag;
use crate::ui::{
    Badge, Banner, Card, CopyButton, EmptyState, Fields, Header, LinkButton, Load, Pager, date,
    error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/webhooks";
const ENDPOINTS: &str = "/webhook_endpoints";

/// The event groups the form offers.
pub const GROUPS: [(&str, &str); 6] = [
    ("order.*", "webhooks.order"),
    ("product.*", "webhooks.product"),
    ("customer.*", "webhooks.customer"),
    ("payment.*", "webhooks.payment"),
    ("fulfillment.*", "webhooks.fulfillment"),
    ("return.*", "webhooks.return"),
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Endpoint {
    pub id: String,
    pub name: Option<String>,
    pub url: String,
    pub status: String,
    #[serde(default)]
    pub subscriptions: Vec<String>,
    pub disabled_reason: Option<String>,
    pub last_delivery_at: Option<String>,
}

impl Endpoint {
    pub fn title(&self) -> String {
        self.name.clone().unwrap_or_else(|| self.url.clone())
    }

    fn last_delivery(&self, timezone: &str) -> String {
        self.last_delivery_at
            .as_deref()
            .map_or_else(|| t("options.none").into(), |at| date(at, timezone))
    }
}

/// A create or rotate answer. Only this carries the signing secret.
#[derive(Clone, PartialEq, Deserialize)]
pub struct Issued {
    #[serde(flatten)]
    pub endpoint: Endpoint,
    pub secret: String,
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_webhooks")
}

pub fn endpoints_path(cursor: Option<&str>) -> String {
    page_path(ENDPOINTS, &[], cursor)
}

pub fn webhook_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("endpoint_disabled", t("error.endpoint_disabled")),
        ("access_denied", t("error.webhook_access")),
        ("concurrent_update", t("error.stale_object")),
    ];
    known_error(err, &known, banner, shown)
}

#[derive(Clone, Copy)]
pub struct WebhookForm {
    pub name: RwSignal<String>,
    pub url: RwSignal<String>,
    pub events: RwSignal<Vec<String>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    editing: StoredValue<Option<Endpoint>>,
}

impl Default for WebhookForm {
    fn default() -> Self {
        Self::new()
    }
}

impl WebhookForm {
    pub fn new() -> Self {
        Self {
            name: RwSignal::new(String::new()),
            url: RwSignal::new(String::new()),
            events: RwSignal::new(Vec::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            editing: StoredValue::new(None),
        }
    }

    pub fn edit(endpoint: &Endpoint) -> Self {
        let form = Self::new();
        form.fill(endpoint);
        form
    }

    fn fill(self, endpoint: &Endpoint) {
        self.name.try_set(endpoint.name.clone().unwrap_or_default());
        self.url.try_set(endpoint.url.clone());
        self.events.try_set(
            endpoint
                .subscriptions
                .iter()
                .filter(|s| offered(s))
                .cloned()
                .collect(),
        );
        self.editing.try_set_value(Some(endpoint.clone()));
    }

    fn others(self) -> Vec<String> {
        self.editing.with_value(|e| {
            e.iter()
                .flat_map(|e| &e.subscriptions)
                .filter(|s| !offered(s))
                .cloned()
                .collect()
        })
    }

    pub fn toggle(self, pattern: &str, on: bool) {
        self.events.update(|events| {
            events.retain(|e| e != pattern);
            if on {
                events.push(pattern.into());
            }
        });
    }

    fn chosen(self) -> Vec<String> {
        self.events.with_untracked(|events| {
            GROUPS
                .iter()
                .filter(|(pattern, _)| events.iter().any(|e| e == pattern))
                .map(|(pattern, _)| (*pattern).to_owned())
                .collect()
        })
    }

    pub fn call(self) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let url = self.url.get_untracked().trim().to_owned();
        let mut found = Fields::new();
        if name.chars().count() > 255 {
            found.insert("name".into(), t("webhooks.name_invalid").into());
        }
        // The kernel decides which addresses are allowed, including development hosts.
        if url.is_empty() || url.len() > 2048 {
            found.insert("url".into(), t("error.invalid_webhook_url").into());
        }
        if invalid(self.errors, self.error, found, t("webhooks.save_error")) {
            return None;
        }
        let chosen = self.chosen();
        let Some(stored) = self.editing.get_value() else {
            let body = json!({ "name": optional(&name), "url": url, "subscriptions": chosen });
            return Some(Call::new("POST", ENDPOINTS, Some(body)));
        };
        let mut body = Map::new();
        if optional(&name) != stored.name.as_deref() {
            body.insert("name".into(), json!(optional(&name)));
        }
        if url != stored.url {
            body.insert("url".into(), json!(url));
        }
        let before: Vec<_> = GROUPS
            .iter()
            .filter(|(p, _)| stored.subscriptions.iter().any(|s| s == p))
            .map(|(p, _)| (*p).to_owned())
            .collect();
        if chosen != before {
            let mut next = chosen;
            next.extend(self.others());
            body.insert("subscriptions".into(), json!(next));
        }
        Some(Call::new(
            "PATCH",
            endpoint_path(&stored.id, ""),
            Some(Value::Object(body)),
        ))
    }

    pub async fn save(self, api: &StoreClient) -> Option<Endpoint> {
        let call = self.call()?;
        match call.send::<Endpoint>(api).await {
            Ok(next) => {
                self.fill(&next);
                Some(next)
            }
            Err(err) => {
                self.refuse(&err);
                None
            }
        }
    }

    fn refuse(self, err: &ClientError) {
        let mut fields = field_errors(err);
        let known = match err.code() {
            "invalid_webhook_url" | "blocked_address" => {
                Some(("url", t("error.invalid_webhook_url")))
            }
            "url_taken" => Some(("url", t("error.url_taken"))),
            "invalid_subscription" => Some(("subscriptions", t("error.invalid_subscription"))),
            _ => None,
        };
        let banner = match known {
            Some((field, copy)) => {
                fields.insert(field.into(), copy.into());
                t("webhooks.save_error").to_owned()
            }
            None => webhook_error(
                err,
                t("webhooks.save_error"),
                &["name", "url", "subscriptions"],
            ),
        };
        self.errors.try_set(fields);
        self.error.try_set(Some(banner));
    }

    pub async fn create(self, api: &StoreClient) -> Option<Issued> {
        let call = self.call()?;
        call.send::<Issued>(api)
            .await
            .map_err(|err| self.refuse(&err))
            .ok()
    }

    pub fn fields(self, busy: Signal<bool>, saving: Signal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        let events = err("subscriptions");
        let others = self.others();
        let help = if others.is_empty() {
            t("webhooks.events_help").to_owned()
        } else {
            t("webhooks.events_kept").replace("{events}", &others.join(", "))
        };
        let checks = GROUPS
            .into_iter()
            .map(|(pattern, label)| {
                view! {
                    <label class="check">
                        <input
                            type="checkbox"
                            value=pattern
                            prop:checked=move || self.events.with(|e| e.iter().any(|e| e == pattern))
                            on:change=move |event| self.toggle(pattern, event_target_checked(&event))
                        />
                        <span>{format!("{} ({pattern})", t(label))}</span>
                    </label>
                }
            })
            .collect_view();
        view! {
            <Banner message=self.error/>
            <Show when=move || saving.get()>
                <p class="eu-label" role="status">{t("webhooks.events_loading")}</p>
            </Show>
            <Show when=move || self.url.with(String::is_empty)>
                <p class="eu-label">{t("webhooks.help")}</p>
            </Show>
            <div class="pair">
                <TextField id="webhook-name" label=t("webhooks.name") value=self.name disabled=busy error=err("name")/>
                <TextField id="webhook-url" label=t("webhooks.url") value=self.url kind="url" disabled=busy error=err("url")/>
            </div>
            <fieldset
                class="plain"
                id="webhook-events"
                disabled=move || busy.get()
                aria-invalid=move || events.with(Option::is_some).then_some("true")
                aria-describedby=move || if events.with(Option::is_some) { "webhook-events-error" } else { "webhook-events-help" }
            >
                <legend class="small">{t("webhooks.events")}</legend>
                <p class="eu-label breakable" id="webhook-events-help">{help}</p>
                <div class="checks">{checks}</div>
                {move || events.get().map(|message| view! {
                    <p class="eu-field-error" id="webhook-events-error" role="alert">{message}</p>
                })}
            </fieldset>
        }
    }
}

/// Shows a newly issued signing secret until it is dismissed.
pub fn secret_panel(secret: RwSignal<Option<String>>) -> impl IntoView + use<> {
    move || {
        secret.get().map(|value| {
            view! {
                <Card title=t("webhooks.secret")>
                    <p role="status">{t("webhooks.secret_once")}</p>
                    <p class="breakable" id="webhook-secret">{value.clone()}</p>
                    <div class="actions start">
                        <CopyButton value=value label=t("webhooks.copy_secret")/>
                        <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| secret.set(None))>
                            {t("webhooks.hide_secret")}
                        </Button>
                    </div>
                </Card>
            }
        })
    }
}

pub fn endpoint_rows(
    rows: Vec<Endpoint>,
    href: &dyn Fn(&str) -> String,
    timezone: &str,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|e| {
            let link = href(&format!("{PAGE}/{}", encode(&e.id)));
            let last = e.last_delivery(timezone);
            let name = e.name.unwrap_or_else(|| t("webhooks.unnamed").into());
            view! {
                <tr>
                    <td><a class="clamp" href=link>{name}</a></td>
                    <td><span class="clamp" title=e.url.clone()>{e.url.clone()}</span></td>
                    <td><Badge status=e.status/></td>
                    <td><span class="eu-label">{last}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("col.name"), t("webhooks.url"), t("col.status"), t("webhooks.last_delivery")]>
            {body}
        </Table>
    }
}

pub fn webhooks_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let query = use_query_map();
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let deleted = take_flag("deleted");
    let notice = RwSignal::new(deleted.then(|| t("webhooks.deleted").to_owned()));
    let secret = RwSignal::new(None::<String>);
    let cursor = RwSignal::new(None::<String>);
    let paged = Signal::derive(move || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = endpoints_path(cursor.get().as_deref());
        async move { api.get::<Page<Endpoint>>(&path).await }
    });
    let context = load_with(
        tenant.api.clone(),
        |api| async move { api::context(&api).await },
    );
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let create = move || view! { <LinkButton href=href(&format!("{PAGE}?new")) label=t("webhooks.create")/> };
    let shown = list_action(list, writable, paged);
    let nav = StoredValue::new(ctx);
    let close = move || nav.with_value(|ctx| ctx.navigate(href(PAGE)));
    let api = StoredValue::new(tenant.api.clone());
    let busy = RwSignal::new(false);

    let form_view = move || {
        if !creating.get() {
            return None;
        }
        notice.set(None);
        secret.set(None);
        let form = WebhookForm::new();
        Some(view! {
            <Card title=t("webhooks.create")>
                <form
                    class="stack"
                    aria-label=t("webhooks.create")
                    novalidate
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() {
                            return;
                        }
                        busy.set(true);
                        let api = api.get_value();
                        spawn_write(async move {
                            let created = form.create(&api).await;
                            if busy.is_disposed() {
                                return;
                            }
                            busy.set(false);
                            if let Some(created) = created {
                                list.restart(cursor);
                                notice.set(Some(saved(t("webhooks.record"))));
                                secret.set(Some(created.secret));
                                if creating.get_untracked() {
                                    close();
                                }
                            }
                        });
                    }
                >
                    {form.fields(busy.into(), busy.into())}
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| close())>
                            {t("common.close_form")}
                        </Button>
                        <Button submit=true loading=busy>
                            {move || if busy.get() { t("webhooks.creating") } else { t("webhooks.create") }}
                        </Button>
                    </div>
                </form>
            </Card>
        })
    };

    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("webhooks.title")>
                {move || (shown.get() && !creating.get()).then(create)}
            </Header>
            <Banner message=notice tone="success"/>
            {secret_panel(secret)}
            {form_view}
            {context.view_as(Some(4), t("webhooks.loading"), t("webhooks.error"), move |context| {
                list.view_as(Some(4), t("webhooks.loading"), t("webhooks.error"), move |page: Page<Endpoint>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        return view! {
                            <EmptyState heading=t("webhooks.empty") body=t("webhooks.empty_body")>
                                {move || (writable && !creating.get()).then(create)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {endpoint_rows(page.data, &href, &context.timezone)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }
                    .into_any()
                })
            })}
        </div>
    }
}

fn offered(pattern: &str) -> bool {
    GROUPS.iter().any(|(p, _)| *p == pattern)
}

fn endpoint_path(id: &str, action: &str) -> String {
    format!("{ENDPOINTS}/{}{action}", encode(id))
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Delivery {
    pub id: String,
    pub event_name: String,
    pub status: String,
    #[serde(default)]
    pub attempts: i32,
    pub response_code: Option<i32>,
    pub error_message: Option<String>,
    pub created_at: String,
}

impl Delivery {
    fn response(&self) -> String {
        match (self.response_code, &self.error_message) {
            (Some(code), _) => code.to_string(),
            (None, Some(message)) => message.clone(),
            (None, None) => t("options.none").into(),
        }
    }
}

pub fn deliveries_path(id: &str, cursor: Option<&str>) -> String {
    page_path(&endpoint_path(id, "/deliveries"), &[], cursor)
}

/// One webhook action that needs no form.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Test,
    Enable,
    Disable,
    Rotate,
    Delete,
    Redeliver(String),
}

impl Action {
    pub fn call(&self, id: &str) -> Call {
        let post = |rest: &str| Call::new("POST", endpoint_path(id, rest), None);
        match self {
            Self::Test => post("/send_test"),
            Self::Enable => post("/enable"),
            Self::Disable => post("/disable"),
            Self::Rotate => post("/rotate_secret"),
            Self::Redeliver(delivery) => {
                post(&format!("/deliveries/{}/redeliver", encode(delivery)))
            }
            Self::Delete => Call::new("DELETE", endpoint_path(id, ""), None),
        }
    }

    fn failure(&self) -> &'static str {
        match self {
            Self::Test => t("webhooks.test_error"),
            Self::Enable => t("webhooks.enable_error"),
            Self::Disable => t("webhooks.disable_error"),
            Self::Rotate => t("webhooks.rotate_error"),
            Self::Delete => t("webhooks.delete_error"),
            Self::Redeliver(_) => t("webhooks.redeliver_error"),
        }
    }

    fn done(&self) -> String {
        match self {
            Self::Test => t("webhooks.test_sent").into(),
            Self::Enable => t("webhooks.enabled").into(),
            Self::Disable => t("webhooks.disabled").into(),
            Self::Rotate => t("webhooks.rotated").into(),
            Self::Delete => t("webhooks.deleted").into(),
            Self::Redeliver(_) => t("webhooks.redelivered").into(),
        }
    }

    fn queues(&self) -> bool {
        matches!(self, Self::Test | Self::Redeliver(_))
    }

    pub fn error(&self, err: &ClientError) -> String {
        // Only actions that open events to a receiver need those events' read permissions.
        if matches!(self, Self::Enable | Self::Rotate | Self::Redeliver(_)) {
            webhook_error(err, self.failure(), &[])
        } else {
            known_error(
                err,
                &[("endpoint_disabled", t("error.endpoint_disabled"))],
                self.failure(),
                &[],
            )
        }
    }
}

/// The read-only values of a webhook.
pub fn endpoint_details(e: &Endpoint, timezone: &str) -> impl IntoView + use<> {
    let events = if e.subscriptions.is_empty() {
        t("webhooks.all_events").to_owned()
    } else {
        e.subscriptions.join(", ")
    };
    let mut rows = vec![
        (t("webhooks.events"), events),
        (t("webhooks.last_delivery"), e.last_delivery(timezone)),
    ];
    if let Some(reason) = &e.disabled_reason {
        rows.push((t("webhooks.reason"), reason.clone()));
    }
    view! {
        <dl class="totals">
            {rows.into_iter().map(|(label, value)| view! {
                <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div>
            }).collect_view()}
        </dl>
    }
}

pub fn delivery_rows(
    rows: Vec<Delivery>,
    timezone: &str,
    redeliver: Option<(RwSignal<Option<Action>>, Signal<bool>, Callback<String>)>,
) -> impl IntoView + use<> {
    let mut columns = vec![
        t("webhooks.event"),
        t("col.status"),
        t("webhooks.response"),
        t("webhooks.attempts"),
        t("webhooks.time"),
    ];
    let redeliver = redeliver.filter(|_| rows.iter().any(|d| d.status == "failed"));
    if redeliver.is_some() {
        columns.push(t("col.actions"));
    }
    let body = rows
        .into_iter()
        .map(|d| {
            let response = d.response();
            let action = redeliver.map(|(current, busy, send)| {
                let id = d.id.clone();
                let own = Action::Redeliver(id.clone());
                let sending = Signal::derive(move || current.with(|c| c.as_ref() == Some(&own)));
                view! {
                    <td class="row-action">
                        {(d.status == "failed").then(|| view! {
                            <Button variant=ButtonVariant::Outline disabled=busy loading=sending on_click=Callback::new(move |_| send.run(id.clone()))>
                                {t("webhooks.redeliver")}
                            </Button>
                        })}
                    </td>
                }
            });
            view! {
                <tr>
                    <td><span class="clamp">{d.event_name}</span></td>
                    <td><Badge status=d.status/></td>
                    <td><span class="clamp num">{response}</span></td>
                    <td class="num">{d.attempts}</td>
                    <td><span class="eu-label">{date(&d.created_at, timezone)}</span></td>
                    {action}
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=columns>{body}</Table> }
}

pub fn webhook_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let path = endpoint_path(ctx.id.as_deref().unwrap_or_default(), "");
    let detail = load_with(tenant.api.clone(), move |api| {
        let path = path.clone();
        async move {
            let endpoint = api.get::<Endpoint>(&path).await?;
            Ok((api::context(&api).await?.timezone, endpoint))
        }
    });
    let back = tenant.href(PAGE);
    let writable = can_write(&tenant.permissions);
    let nav = StoredValue::new(ctx);
    view! {
        <div class="stack page">
            <a href=tenant.href("settings") class="back">{t("settings.back")}</a>
            <a href=back class="back">{t("webhooks.back")}</a>
            {detail.record_as(t("webhooks.detail_loading"), t("webhooks.detail_error"), move |(timezone, endpoint): (String, Endpoint)| {
                let cursor = RwSignal::new(None::<String>);
                let id = endpoint.id.clone();
                let deliveries = load_with(tenant.api.clone(), move |api| {
                    let path = deliveries_path(&id, cursor.get().as_deref());
                    async move { api.get::<Page<Delivery>>(&path).await }
                });
                let page = Detail {
                    api: StoredValue::new(tenant.api.clone()),
                    store: StoredValue::new(tenant.api.store_id().to_owned()),
                    id: StoredValue::new(endpoint.id.clone()),
                    nav,
                    form: WebhookForm::edit(&endpoint),
                    endpoint: RwSignal::new(endpoint),
                    deliveries,
                    cursor,
                    busy: RwSignal::new(None),
                    saving: RwSignal::new(false),
                    editing: RwSignal::new(false),
                    reads: StoredValue::new(0),
                    error: RwSignal::new(None),
                    notice: RwSignal::new(None),
                    secret: RwSignal::new(None),
                    writable,
                };
                page.view(timezone)
            })}
        </div>
    }
}

#[derive(Clone, Copy)]
struct Detail {
    api: StoredValue<StoreClient>,
    store: StoredValue<String>,
    id: StoredValue<String>,
    nav: StoredValue<RouteCtx>,
    form: WebhookForm,
    endpoint: RwSignal<Endpoint>,
    deliveries: Load<Page<Delivery>>,
    cursor: RwSignal<Option<String>>,
    busy: RwSignal<Option<Action>>,
    saving: RwSignal<bool>,
    editing: RwSignal<bool>,
    /// Counts reads and writes, so a background refresh never overwrites a newer one.
    reads: StoredValue<u64>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    secret: RwSignal<Option<String>>,
    writable: bool,
}

impl Detail {
    fn working(self) -> Signal<bool> {
        Signal::derive(move || self.busy.with(Option::is_some) || self.saving.get())
    }

    fn doing(self, action: Action) -> Signal<bool> {
        Signal::derive(move || self.busy.with(|b| b.as_ref() == Some(&action)))
    }

    fn working_now(self) -> bool {
        self.busy.with_untracked(Option::is_some) || self.saving.get_untracked()
    }

    fn start(self, action: Option<Action>) -> bool {
        if self.working_now() {
            return false;
        }
        self.saving.set(action.is_none());
        self.busy.set(action);
        self.error.set(None);
        self.notice.set(None);
        self.reads.update_value(|n| *n += 1);
        true
    }

    fn save(self) {
        if !self.start(None) {
            return;
        }
        let api = self.api.get_value();
        spawn_write(async move {
            let next = self.form.save(&api).await;
            if self.busy.is_disposed() {
                return;
            }
            self.saving.set(false);
            if let Some(next) = next {
                self.endpoint.set(next);
                self.editing.set(false);
                self.notice.set(Some(saved(t("webhooks.record"))));
            }
        });
    }

    /// Runs one write at a time and rereads what it changed before finishing.
    fn run(self, action: Action) {
        if !self.start(Some(action.clone())) {
            return;
        }
        let api = self.api.get_value();
        let id = self.id.get_value();
        let shown = self.cursor.get_untracked();
        spawn_write(async move {
            let mut next = None;
            let mut secret = None;
            let mut stale = false;
            let call = action.call(&id);
            let result = match &action {
                Action::Test | Action::Redeliver(_) => call.send::<Delivery>(&api).await.map(drop),
                Action::Rotate => call.send::<Issued>(&api).await.map(|issued| {
                    next = Some(issued.endpoint);
                    secret = Some(issued.secret);
                }),
                Action::Delete => call.send::<Value>(&api).await.map(drop),
                Action::Enable | Action::Disable => call
                    .send::<Endpoint>(&api)
                    .await
                    .map(|endpoint| next = Some(endpoint)),
            };
            let ok = match result {
                Ok(()) => true,
                Err(err) => {
                    stale = err.code() == "endpoint_disabled" || api::unsettled(&err);
                    self.error.try_set(Some(action.error(&err)));
                    false
                }
            };
            if self.busy.is_disposed() {
                return;
            }
            if ok && action == Action::Delete {
                self.secret.set(None);
                let href = self
                    .store
                    .with_value(|s| store_href(s, &format!("{PAGE}?deleted")));
                self.nav.with_value(|ctx| ctx.navigate(href));
                return;
            }
            if action == Action::Rotate && (ok || stale) {
                self.secret.set(secret);
            }
            if stale {
                next = api.get::<Endpoint>(&endpoint_path(&id, "")).await.ok();
            }
            if let Some(next) = next {
                self.endpoint.try_set(next);
            }
            let refresh = (ok && (action.queues() || action == Action::Disable)) || stale;
            if refresh {
                let queued = ok && action.queues();
                let cursor = if queued { None } else { shown.clone() };
                let page = api
                    .get::<Page<Delivery>>(&deliveries_path(&id, cursor.as_deref()))
                    .await;
                if self.busy.is_disposed() {
                    return;
                }
                if queued && shown.is_some() {
                    self.cursor.set(None);
                } else if self.cursor.get_untracked() == shown {
                    self.deliveries.replace(page);
                }
            }
            self.busy.try_set(None);
            if ok {
                self.notice.try_set(Some(action.done()));
                if action.queues() {
                    self.follow(5);
                }
            }
            // These controls sit below the fold on phones, away from the outcome.
            if action != Action::Test {
                focus_later("webhook-header".into());
            }
        });
    }

    /// Rereads deliveries in place, and again while one is still pending.
    fn refresh(self, follow: u8) {
        let Some(api) = self.api.try_get_value() else {
            return;
        };
        let id = self.id.get_value();
        let shown = self.cursor.get_untracked();
        self.reads.update_value(|n| *n += 1);
        let read = self.reads.get_value();
        spawn_write(async move {
            let page = api
                .get::<Page<Delivery>>(&deliveries_path(&id, shown.as_deref()))
                .await;
            let endpoint = api.get::<Endpoint>(&endpoint_path(&id, "")).await;
            if self.reads.try_get_value() != Some(read) || self.cursor.get_untracked() != shown {
                return;
            }
            let pending = page
                .as_ref()
                .is_ok_and(|p| p.data.iter().any(|d| d.status == "pending"));
            self.deliveries.replace(page);
            if let Ok(endpoint) = endpoint {
                self.endpoint.set(endpoint);
            }
            if pending && follow > 0 {
                self.follow(follow - 1);
            }
        });
    }

    fn follow(self, left: u8) {
        let read = self.reads.get_value();
        set_timeout(
            move || {
                if self.reads.try_get_value() == Some(read) {
                    self.refresh(left);
                }
            },
            std::time::Duration::from_secs(1),
        );
    }

    fn view(self, timezone: String) -> impl IntoView + use<> {
        let timezone = StoredValue::new(timezone);
        let working = self.working();
        let writable = self.writable;
        let active = Memo::new(move |_| self.endpoint.with(|e| e.status == "active"));
        let confirm_disable = RwSignal::new(false);
        let confirm_rotate = RwSignal::new(false);
        let confirm_delete = RwSignal::new(false);
        let testing = self.doing(Action::Test);
        let saving = self.saving;
        let editing = self.editing;
        let details = move || {
            self.endpoint
                .with(|e| timezone.with_value(|tz| endpoint_details(e, tz)))
        };
        let redeliver = writable.then(|| {
            (
                self.busy,
                working,
                Callback::new(move |id: String| self.run(Action::Redeliver(id))),
            )
        });
        let open_edit = Callback::new(move |_| {
            self.endpoint.with_untracked(|e| self.form.fill(e));
            self.form.errors.set(Fields::new());
            self.form.error.set(None);
            self.notice.set(None);
            self.error.set(None);
            editing.set(true);
        });
        let summary = move || {
            if editing.get() {
                return view! {
                    <Card title=t("webhooks.edit")>
                        <form
                            class="stack"
                            aria-label=t("webhooks.save")
                            novalidate
                            on:submit=move |event| {
                                event.prevent_default();
                                self.save();
                            }
                        >
                            {self.form.fields(working, saving.into())}
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=working on_click=Callback::new(move |_| editing.set(false))>
                                    {t("common.close_form")}
                                </Button>
                                <Button variant=ButtonVariant::Outline submit=true disabled=working loading=saving>
                                    {move || if saving.get() { t("webhooks.saving") } else { t("webhooks.save") }}
                                </Button>
                            </div>
                        </form>
                    </Card>
                }
                .into_any();
            }
            view! {
                <Card title=t("webhooks.record")>
                    {details}
                    {writable.then(|| view! {
                        <div class="actions start divider">
                            <Button variant=ButtonVariant::Outline disabled=working on_click=open_edit>
                                {t("webhooks.edit")}
                            </Button>
                            {move || if active.get() {
                                view! {
                                    <Button variant=ButtonVariant::Destructive disabled=working loading=self.doing(Action::Disable) on_click=Callback::new(move |_| confirm_disable.set(true))>
                                        {t("webhooks.disable")}
                                    </Button>
                                }
                                .into_any()
                            } else {
                                view! {
                                    <Button variant=ButtonVariant::Outline disabled=working loading=self.doing(Action::Enable) on_click=Callback::new(move |_| self.run(Action::Enable))>
                                        {t("webhooks.enable")}
                                    </Button>
                                }
                                .into_any()
                            }}
                            <Button variant=ButtonVariant::Destructive disabled=working loading=self.doing(Action::Rotate) on_click=Callback::new(move |_| confirm_rotate.set(true))>
                                {t("webhooks.rotate")}
                            </Button>
                            <Button variant=ButtonVariant::Destructive disabled=working loading=self.doing(Action::Delete) on_click=Callback::new(move |_| confirm_delete.set(true))>
                                {t("webhooks.delete")}
                            </Button>
                        </div>
                    })}
                </Card>
            }
            .into_any()
        };
        let deliveries = view! {
            <Card title=t("webhooks.deliveries")>
                {self.deliveries.view_as(Some(5), t("webhooks.deliveries_loading"), t("webhooks.deliveries_error"), move |page: Page<Delivery>| {
                    let refresh = view! {
                        <Button variant=ButtonVariant::Outline disabled=working on_click=Callback::new(move |_| self.refresh(0))>
                            {t("webhooks.refresh")}
                        </Button>
                    };
                    if page.data.is_empty() && self.cursor.with_untracked(Option::is_none) {
                        return view! {
                            <EmptyState heading=t("webhooks.deliveries_empty") body=t("webhooks.deliveries_empty_body")>{refresh}</EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <div class="spread">
                            <p class="eu-label">{items(page.data.len())}</p>
                            {refresh}
                        </div>
                        {timezone.with_value(|tz| delivery_rows(page.data, tz, redeliver))}
                        <Pager cursor=self.cursor next=page.meta.next_cursor/>
                    }
                    .into_any()
                })}
            </Card>
        };
        view! {
            <header class="page-header top" id="webhook-header" tabindex="-1">
                <div class="stack tight">
                    <h1>{move || self.endpoint.with(Endpoint::title)}</h1>
                    <div class="actions start">
                        {move || view! { <Badge status=self.endpoint.with(|e| e.status.clone())/> }}
                        {move || self.endpoint.with(|e| e.name.is_some().then(|| view! { <span class="breakable">{e.url.clone()}</span> }))}
                    </div>
                </div>
                {writable.then(|| view! {
                    <div class="actions">
                        <Button disabled=working loading=testing on_click=Callback::new(move |_| self.run(Action::Test))>
                            {move || if testing.get() { t("webhooks.testing") } else { t("webhooks.test") }}
                        </Button>
                    </div>
                })}
            </header>
            <Banner message=self.notice tone="success"/>
            <Banner message=self.error/>
            {secret_panel(self.secret)}
            <Show when=move || !active.get()>
                <div class="notice"><EmptyState heading=t("webhooks.off") body=t("webhooks.off_body")/></div>
            </Show>
            {summary}
            {deliveries}
            {writable.then(|| view! {
                <ConfirmDialog
                    open=confirm_disable
                    title=t("webhooks.disable")
                    message=t("webhooks.disable_confirm")
                    confirm_label=t("webhooks.disable")
                    dismiss_label=t("webhooks.keep_on")
                    destructive=true
                    on_confirm=Callback::new(move |()| self.run(Action::Disable))
                />
                <ConfirmDialog
                    open=confirm_rotate
                    title=t("webhooks.rotate")
                    message=t("webhooks.rotate_confirm")
                    confirm_label=t("webhooks.rotate")
                    dismiss_label=t("webhooks.keep_secret")
                    destructive=true
                    on_confirm=Callback::new(move |()| self.run(Action::Rotate))
                />
                <ConfirmDialog
                    open=confirm_delete
                    title=t("webhooks.delete")
                    message=t("webhooks.delete_confirm")
                    confirm_label=t("webhooks.delete")
                    dismiss_label=t("webhooks.keep")
                    destructive=true
                    on_confirm=Callback::new(move |()| self.run(Action::Delete))
                />
            })}
        }
    }
}
