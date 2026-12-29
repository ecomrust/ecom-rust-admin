//! The webhook list, its create form, and the one-time signing secret.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, Call, Page, optional, page_path};
use crate::inventory::{invalid, list_action, saved};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, CopyButton, EmptyState, Fields, Header, LinkButton, Pager, date,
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
        }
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
        let body = json!({ "name": optional(&name), "url": url, "subscriptions": self.chosen() });
        Some(Call::new("POST", ENDPOINTS, Some(body)))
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

    pub fn fields(self, busy: Signal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        let events = err("subscriptions");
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
            <Show when=move || busy.get()>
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
                <p class="eu-label" id="webhook-events-help">{t("webhooks.events_help")}</p>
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
            let link = href(&format!("{PAGE}/{}", api::encode(&e.id)));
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
    let notice = RwSignal::new(None::<String>);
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
                    {form.fields(busy.into())}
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
