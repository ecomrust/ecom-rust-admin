//! Store settings for name, mail, holds, and the default market return window.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, TextField};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, Call, encode, optional};
use crate::inventory::{invalid, saved, whole};
use crate::locale::t;
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, Checkbox, Fields, Header, error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/store";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Store {
    pub name: String,
    pub timezone: String,
    pub storefront_url: Option<String>,
    pub sender_email: Option<String>,
    pub support_email: Option<String>,
    pub send_customer_emails: bool,
    pub reservation_hold_minutes: i32,
    pub lock_version: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Market {
    pub id: String,
    pub is_default: bool,
    pub return_window_days: Option<i32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub store: Store,
    pub market: Market,
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_settings")
}

pub async fn load(api: &StoreClient) -> Result<Loaded, ClientError> {
    let store = api.get::<Store>("/store").await?;
    let market = api::list::<Market>(api, "/markets")
        .await?
        .into_iter()
        .find(|m| m.is_default)
        .ok_or_else(|| ClientError::Decode("no default market".into()))?;
    Ok(Loaded { store, market })
}

fn store_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    known_error(
        err,
        &[("stale_object", t("error.stale_object"))],
        banner,
        shown,
    )
}

fn shown_fields(err: &ClientError) -> Fields {
    let mut fields = field_errors(err);
    for (key, copy) in [
        ("name", t("delivery.name_invalid")),
        ("timezone", t("store.timezone_invalid")),
        ("storefront_url", t("store.storefront_invalid")),
        ("sender_email", t("store.email_invalid")),
        ("support_email", t("store.email_invalid")),
        ("reservation_hold_minutes", t("store.hold_invalid")),
        ("return_window_days", t("store.return_invalid")),
    ] {
        if fields.contains_key(key) {
            fields.insert(key.into(), copy.into());
        }
    }
    fields
}

#[derive(Clone, Copy)]
pub struct StoreForm {
    pub name: RwSignal<String>,
    pub timezone: RwSignal<String>,
    pub storefront_url: RwSignal<String>,
    pub sender_email: RwSignal<String>,
    pub support_email: RwSignal<String>,
    pub send_customer_emails: RwSignal<bool>,
    pub hold: RwSignal<String>,
    pub return_window: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    lock_version: StoredValue<i32>,
    market_id: StoredValue<String>,
}

impl StoreForm {
    pub fn new(loaded: &Loaded) -> Self {
        Self {
            name: RwSignal::new(loaded.store.name.clone()),
            timezone: RwSignal::new(loaded.store.timezone.clone()),
            storefront_url: RwSignal::new(loaded.store.storefront_url.clone().unwrap_or_default()),
            sender_email: RwSignal::new(loaded.store.sender_email.clone().unwrap_or_default()),
            support_email: RwSignal::new(loaded.store.support_email.clone().unwrap_or_default()),
            send_customer_emails: RwSignal::new(loaded.store.send_customer_emails),
            hold: RwSignal::new(loaded.store.reservation_hold_minutes.to_string()),
            return_window: RwSignal::new(
                loaded
                    .market
                    .return_window_days
                    .map(|days| days.to_string())
                    .unwrap_or_default(),
            ),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            lock_version: StoredValue::new(loaded.store.lock_version),
            market_id: StoredValue::new(loaded.market.id.clone()),
        }
    }

    pub fn call(self) -> Option<(Call, Call)> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let timezone = self.timezone.get_untracked().trim().to_owned();
        let storefront = self.storefront_url.get_untracked();
        let sender = self.sender_email.get_untracked();
        let support = self.support_email.get_untracked();
        let hold = self.hold.get_untracked();
        let window = self.return_window.get_untracked();
        let mut found = Fields::new();
        if name.is_empty() || name.chars().count() > 255 {
            found.insert("name".into(), t("delivery.name_invalid").into());
        }
        if timezone.is_empty() {
            found.insert("timezone".into(), t("store.timezone_invalid").into());
        }
        if let Some(url) = optional(&storefront)
            && !(url.starts_with("http://") || url.starts_with("https://"))
        {
            found.insert(
                "storefront_url".into(),
                t("store.storefront_invalid").into(),
            );
        }
        let hold_minutes = whole(&hold).filter(|n| (1..=1440).contains(n));
        if hold_minutes.is_none() {
            found.insert(
                "reservation_hold_minutes".into(),
                t("store.hold_invalid").into(),
            );
        }
        let window_days = if window.trim().is_empty() {
            Some(None)
        } else {
            whole(&window).filter(|n| *n > 0).map(Some)
        };
        if window_days.is_none() {
            found.insert(
                "return_window_days".into(),
                t("store.return_invalid").into(),
            );
        }
        if invalid(self.errors, self.error, found, t("store.save_error")) {
            return None;
        }
        let store = Call::new(
            "PATCH",
            "/store",
            Some(json!({
                "name": name,
                "timezone": timezone,
                "storefront_url": optional(&storefront),
                "sender_email": optional(&sender),
                "support_email": optional(&support),
                "send_customer_emails": self.send_customer_emails.get_untracked(),
                "reservation_hold_minutes": hold_minutes,
                "lock_version": self.lock_version.get_value(),
            })),
        );
        let market = Call::new(
            "PATCH",
            format!("/markets/{}", encode(&self.market_id.get_value())),
            Some(json!({ "return_window_days": window_days.flatten() })),
        );
        Some((store, market))
    }

    pub async fn submit(self, api: &StoreClient) -> Option<Loaded> {
        let (store_call, market_call) = self.call()?;
        let shown = [
            "name",
            "timezone",
            "storefront_url",
            "sender_email",
            "support_email",
            "reservation_hold_minutes",
            "return_window_days",
        ];
        let store = match store_call.send::<Store>(api).await {
            Ok(store) => store,
            Err(err) => {
                self.errors.try_set(shown_fields(&err));
                self.error
                    .try_set(Some(store_error(&err, t("store.save_error"), &shown)));
                return None;
            }
        };
        self.lock_version.try_set_value(store.lock_version);
        let market = match market_call.send::<Market>(api).await {
            Ok(market) => market,
            Err(err) => {
                self.errors.try_set(shown_fields(&err));
                self.error
                    .try_set(Some(store_error(&err, t("store.save_error"), &shown)));
                return None;
            }
        };
        Some(Loaded { store, market })
    }

    pub fn fields(self, busy: RwSignal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        view! {
            <Banner message=self.error/>
            <p class="eu-label">{t("store.help")}</p>
            <TextField id="store-name" label=t("store.name") value=self.name disabled=busy error=err("name")/>
            <TextField id="store-timezone" label=t("store.timezone") value=self.timezone disabled=busy error=err("timezone")/>
            <TextField id="store-storefront" label=t("store.storefront") value=self.storefront_url disabled=busy error=err("storefront_url")/>
            <TextField id="store-sender" label=t("store.sender") value=self.sender_email disabled=busy error=err("sender_email")/>
            <TextField id="store-support" label=t("store.support") value=self.support_email disabled=busy error=err("support_email")/>
            <Checkbox legend=t("store.emails") label=t("store.send_emails") value=self.send_customer_emails disabled=busy/>
            <TextField id="store-hold" label=t("store.hold") value=self.hold disabled=busy error=err("reservation_hold_minutes")/>
            <TextField id="store-return" label=t("store.return_window") value=self.return_window disabled=busy error=err("return_window_days")/>
            <p class="eu-label">{t("store.return_help")}</p>
        }
    }
}

fn details(loaded: &Loaded) -> impl IntoView + use<> {
    let blank = || t("options.none").to_owned();
    let rows = vec![
        (t("store.name"), loaded.store.name.clone()),
        (t("store.timezone"), loaded.store.timezone.clone()),
        (
            t("store.storefront"),
            loaded.store.storefront_url.clone().unwrap_or_else(blank),
        ),
        (
            t("store.sender"),
            loaded.store.sender_email.clone().unwrap_or_else(blank),
        ),
        (
            t("store.support"),
            loaded.store.support_email.clone().unwrap_or_else(blank),
        ),
        (
            t("store.send_emails"),
            if loaded.store.send_customer_emails {
                t("store.emails_on")
            } else {
                t("store.emails_off")
            }
            .into(),
        ),
        (
            t("store.hold"),
            loaded.store.reservation_hold_minutes.to_string(),
        ),
        (
            t("store.return_window"),
            loaded
                .market
                .return_window_days
                .map(|days| days.to_string())
                .unwrap_or_else(|| t("store.unlimited").into()),
        ),
    ];
    view! {
        <dl class="totals">
            {rows
                .into_iter()
                .map(|(label, value)| view! {
                    <div><dt class="eu-label">{label}</dt><dd class="breakable">{value}</dd></div>
                })
                .collect_view()}
        </dl>
    }
}

pub fn store_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let api = StoredValue::new(tenant.api.clone());
    let href = store_href(tenant.api.store_id(), "settings");
    let record = load_with(tenant.api.clone(), |api| async move { load(&api).await });
    let busy = RwSignal::new(false);
    let notice = RwSignal::new(None::<String>);
    view! {
        <div class="stack page">
            <a href=href class="back">{t("settings.back")}</a>
            <Header title=t("store.title")/>
            <Banner message=notice tone="success"/>
            {record.record_as(t("store.loading"), t("store.load_error"), move |loaded: Loaded| {
                view! { <Card title=t("store.title")>{form(loaded, writable, busy, notice, api, record)}</Card> }
            })}
        </div>
    }
}

fn form(
    loaded: Loaded,
    writable: bool,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    api: StoredValue<StoreClient>,
    record: crate::ui::Load<Loaded>,
) -> AnyView {
    if !writable {
        return details(&loaded).into_any();
    }
    let form = StoreForm::new(&loaded);
    view! {
        <form
            class="stack"
            aria-label=t("store.save")
            novalidate
            on:submit=move |event| {
                event.prevent_default();
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                notice.set(None);
                let api = api.get_value();
                spawn_write(async move {
                    let saved_ok = form.submit(&api).await.is_some();
                    if busy.is_disposed() {
                        return;
                    }
                    busy.set(false);
                    if saved_ok {
                        notice.try_set(Some(saved(t("store.record"))));
                        record.reload();
                    }
                });
            }
        >
            {form.fields(busy)}
            <div class="actions">
                <Button submit=true disabled=busy loading=busy>
                    {move || if busy.get() { t("store.saving") } else { t("store.save") }}
                </Button>
            </div>
        </form>
    }
    .into_any()
}
