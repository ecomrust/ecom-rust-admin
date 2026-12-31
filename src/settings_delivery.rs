//! The settings index and the delivery zone and method screens.

use ecom_dashboard_core::{ClientError, Permissions, Route, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, MoneyText, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, encode, optional};
use crate::inventory::{invalid, saved, whole};
use crate::locale::{items, t};
use crate::product_form::is_price;
use crate::products::{header_action, load_with, tenant};
use crate::settings_locations::{self, Location};
use crate::transfers::take_flag;
use crate::ui::{
    Banner, Card, Checkbox, Choices, EmptyState, Fields, Header, LinkButton, Load, Select,
    error_for, field_errors, known_error, spawn_write,
};

const PAGE: &str = "settings/delivery";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub fulfillment_type: String,
    pub delivery_zone: Option<ZoneRef>,
    pub calculator: Calculator,
    pub estimated_transit_business_days_min: Option<i32>,
    pub estimated_transit_business_days_max: Option<i32>,
    pub storefront_visible: bool,
    #[serde(default)]
    pub stock_location_ids: Vec<String>,
    pub editable: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ZoneRef {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Calculator {
    pub kind: String,
    pub amount: Option<String>,
    pub currency: String,
}

/// The label of a fulfillment type.
pub fn type_label(kind: &str) -> String {
    match kind {
        "shipping" => t("delivery.shipping"),
        "pickup" => t("delivery.pickup"),
        "digital" => t("delivery.digital"),
        other => return other.into(),
    }
    .into()
}

impl Method {
    pub fn digital(&self) -> bool {
        self.fulfillment_type == "digital"
    }

    pub fn can_edit(&self, permissions: &Permissions) -> bool {
        self.editable && !self.digital() && permissions.can("write_delivery_methods")
    }

    pub fn pickup(&self) -> bool {
        self.fulfillment_type == "pickup"
    }

    fn zone(&self) -> String {
        if self.pickup() {
            return t("options.none").into();
        }
        match &self.delivery_zone {
            Some(zone) => zone.name.clone(),
            None => t("delivery.everywhere").into(),
        }
    }

    pub fn transit(&self) -> String {
        match (
            self.estimated_transit_business_days_min,
            self.estimated_transit_business_days_max,
        ) {
            (Some(min), Some(max)) if min != max => format!("{min}–{max}"),
            (Some(days), Some(_)) => days.to_string(),
            (Some(min), None) => format!("{min}+"),
            (None, Some(max)) => t("delivery.up_to").replace("{days}", &max.to_string()),
            (None, None) => t("options.none").into(),
        }
    }

    fn visibility(&self) -> &'static str {
        if self.storefront_visible {
            t("delivery.visible")
        } else {
            t("delivery.hidden")
        }
    }

    fn rate(&self) -> AnyView {
        let Some(amount) = self.calculator.amount.clone() else {
            return view! { <span class="muted">{t("delivery.unpriced")}</span> }.into_any();
        };
        let each = (self.calculator.kind == "per_item").then(|| t("delivery.each"));
        view! {
            <MoneyText amount=amount currency=self.calculator.currency.clone()/>
            {each.map(|each| view! { <span class="eu-label">" "{each}</span> })}
        }
        .into_any()
    }
}

pub async fn zones(api: &StoreClient) -> Result<Vec<Zone>, ClientError> {
    api::list(api, "/delivery_zones").await
}

/// The store's delivery methods, or `None` without calling the API when the caller cannot read them.
pub async fn methods(
    api: &StoreClient,
    permissions: &Permissions,
) -> Result<Option<Vec<Method>>, ClientError> {
    if !permissions.can("read_delivery_methods") {
        return Ok(None);
    }
    api::list(api, "/delivery_methods").await.map(Some)
}

pub fn delivery_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("name_taken", t("error.name_taken")),
        ("not_editable", t("error.not_editable")),
        ("invalid_transition", t("error.not_editable")),
    ];
    known_error(err, &known, banner, shown)
}

fn fail(
    err: &ClientError,
    errors: RwSignal<Fields>,
    banner: RwSignal<Option<String>>,
    message: &str,
    shown: &[&str],
) {
    if err.code() == "name_taken" {
        errors.try_set(Fields::from([(
            "name".into(),
            t("error.name_taken").into(),
        )]));
        banner.try_set(Some(message.into()));
        return;
    }
    errors.try_set(field_errors(err));
    banner.try_set(Some(delivery_error(err, message, shown)));
}

fn check_name(name: &str, found: &mut Fields) {
    if name.is_empty() || name.chars().count() > 255 {
        found.insert("name".into(), t("delivery.name_invalid").into());
    }
}

fn save_call(path: &str, id: Option<&str>, body: Value) -> Call {
    match id {
        Some(id) => Call::new("PATCH", format!("{path}/{}", encode(id)), Some(body)),
        None => Call::new("POST", path, Some(body)),
    }
}

/// The country codes in a comma-separated list, or `None` when one is malformed.
pub fn country_codes(value: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for code in value.split(',').map(str::trim).filter(|c| !c.is_empty()) {
        if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_alphabetic()) {
            return None;
        }
        let code = code.to_ascii_uppercase();
        if !out.contains(&code) {
            out.push(code);
        }
    }
    (1..=300).contains(&out.len()).then_some(out)
}

#[derive(Clone, Copy, Default)]
pub struct ZoneForm {
    pub name: RwSignal<String>,
    pub members: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl ZoneForm {
    pub fn new(zone: Option<&Zone>) -> Self {
        let form = Self::default();
        if let Some(zone) = zone {
            form.name.set(zone.name.clone());
            form.members.set(zone.members.join(", "));
        }
        form
    }

    pub async fn submit(self, api: &StoreClient, id: Option<&str>) -> Option<Zone> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let members = country_codes(&self.members.get_untracked());
        let mut found = Fields::new();
        check_name(&name, &mut found);
        if members.is_none() {
            found.insert("members".into(), t("delivery.members_invalid").into());
        }
        let message = t("delivery.zone_save_error");
        if invalid(self.errors, self.error, found, message) {
            return None;
        }
        let call = save_call(
            "/delivery_zones",
            id,
            json!({ "name": name, "members": members }),
        );
        match call.send(api).await {
            Ok(zone) => Some(zone),
            Err(err) => {
                fail(&err, self.errors, self.error, message, &["name", "members"]);
                None
            }
        }
    }
}

const MIN: &str = "estimated_transit_business_days_min";
const MAX: &str = "estimated_transit_business_days_max";

#[derive(Clone, Copy)]
pub struct MethodForm {
    pub name: RwSignal<String>,
    pub delivery: RwSignal<&'static str>,
    pub locations: RwSignal<Vec<String>>,
    pub zone: RwSignal<String>,
    pub kind: RwSignal<&'static str>,
    pub amount: RwSignal<String>,
    pub min: RwSignal<String>,
    pub max: RwSignal<String>,
    pub visible: RwSignal<bool>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

fn days(value: &str, field: &str, found: &mut Fields) -> Option<i32> {
    let value = optional(value)?;
    let days = whole(value).filter(|n| (1..=365).contains(n));
    if days.is_none() {
        found.insert(field.into(), t("delivery.days_invalid").into());
    }
    days
}

impl MethodForm {
    pub fn new(method: Option<&Method>) -> Self {
        let form = Self {
            name: RwSignal::new(String::new()),
            delivery: RwSignal::new("shipping"),
            locations: RwSignal::new(Vec::new()),
            zone: RwSignal::new(String::new()),
            kind: RwSignal::new("flat_rate"),
            amount: RwSignal::new(String::new()),
            min: RwSignal::new(String::new()),
            max: RwSignal::new(String::new()),
            visible: RwSignal::new(true),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        };
        if let Some(method) = method {
            form.fill(method);
        }
        form
    }

    fn fill(self, method: &Method) {
        let text = |days: Option<i32>| days.map(|d| d.to_string()).unwrap_or_default();
        self.name.try_set(method.name.clone());
        self.delivery.try_set(if method.pickup() {
            "pickup"
        } else {
            "shipping"
        });
        self.locations.try_set(method.stock_location_ids.clone());
        self.zone.try_set(
            method
                .delivery_zone
                .as_ref()
                .map(|z| z.id.clone())
                .unwrap_or_default(),
        );
        self.kind.try_set(if method.calculator.kind == "per_item" {
            "per_item"
        } else {
            "flat_rate"
        });
        self.amount
            .try_set(method.calculator.amount.clone().unwrap_or_default());
        self.min
            .try_set(text(method.estimated_transit_business_days_min));
        self.max
            .try_set(text(method.estimated_transit_business_days_max));
        self.visible.try_set(method.storefront_visible);
    }

    pub fn call(self, id: Option<&str>) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let amount = self.amount.get_untracked().trim().to_owned();
        let mut found = Fields::new();
        check_name(&name, &mut found);
        if !is_price(&amount) {
            found.insert("calculator".into(), t("product.price_invalid").into());
        }
        let min = days(&self.min.get_untracked(), MIN, &mut found);
        let max = days(&self.max.get_untracked(), MAX, &mut found);
        if let (Some(min), Some(max)) = (min, max)
            && max < min
        {
            found.insert(MAX.into(), t("delivery.max_invalid").into());
        }
        let delivery = self.delivery.get_untracked();
        let locations = self.locations.get_untracked();
        if delivery == "pickup" && !(1..=100).contains(&locations.len()) {
            found.insert(
                "stock_location_ids".into(),
                t("delivery.locations_invalid").into(),
            );
        }
        if invalid(
            self.errors,
            self.error,
            found,
            t("delivery.method_save_error"),
        ) {
            return None;
        }
        let zone = self.zone.get_untracked();
        let mut body = json!({
            "name": name,
            "fulfillment_type": delivery,
            "delivery_zone_id": optional(&zone),
            "calculator": { "kind": self.kind.get_untracked(), "amount": amount },
            "estimated_transit_business_days_min": min,
            "estimated_transit_business_days_max": max,
            "storefront_visible": self.visible.get_untracked(),
        });
        if delivery == "pickup" {
            body["delivery_zone_id"] = Value::Null;
            body["stock_location_ids"] = json!(locations);
        }
        Some(save_call("/delivery_methods", id, body))
    }

    pub async fn submit(self, api: &StoreClient, id: Option<&str>) -> Option<Method> {
        let call = self.call(id)?;
        match call.send::<Method>(api).await {
            Ok(method) => {
                self.fill(&method);
                Some(method)
            }
            Err(err) => {
                fail(
                    &err,
                    self.errors,
                    self.error,
                    t("delivery.method_save_error"),
                    &[
                        "name",
                        "fulfillment_type",
                        "stock_location_ids",
                        "delivery_zone_id",
                        "calculator",
                        MIN,
                        MAX,
                    ],
                );
                None
            }
        }
    }

    fn fields(
        self,
        zones: Vec<Zone>,
        places: Option<Load<Vec<Location>>>,
        store: String,
        currency: &str,
        busy: RwSignal<bool>,
    ) -> impl IntoView + use<> {
        let options: Vec<_> = zones.into_iter().map(|z| (z.id, z.name)).collect();
        let err = move |key: &'static str| error_for(self.errors, key);
        let amount = format!("{} ({currency})", t("delivery.amount"));
        let pickup = move || self.delivery.get() == "pickup";
        let options = StoredValue::new(options);
        let store = StoredValue::new(store);
        view! {
            <Banner message=self.error/>
            <Show when=move || self.name.with(String::is_empty) && self.amount.with(String::is_empty)>
                <p class="eu-label">{t("delivery.method_help")}</p>
            </Show>
            <TextField id="method-name" label=t("delivery.method_name") value=self.name disabled=busy error=err("name")/>
            <Choices
                name="method-type"
                legend=t("delivery.type")
                value=self.delivery
                choices=vec![("shipping", t("delivery.shipping")), ("pickup", t("delivery.pickup"))]
                disabled=busy
                error=err("fulfillment_type")
            />
            <Show
                when=pickup
                fallback=move || view! {
                    <Select
                        id="method-zone"
                        label=t("delivery.zone_optional")
                        value=self.zone
                        options=options.get_value()
                        blank=t("delivery.everywhere")
                        disabled=busy
                        error=err("delivery_zone_id")
                    />
                }
            >
                {self.places(places, store, busy)}
            </Show>
            <Choices
                name="method-rate"
                legend=t("delivery.rate")
                value=self.kind
                choices=vec![("flat_rate", t("delivery.flat_rate")), ("per_item", t("delivery.per_item"))]
                disabled=busy
            />
            <TextField id="method-amount" label=amount value=self.amount disabled=busy error=err("calculator")/>
            <div class="pair">
                <TextField id="method-min" label=t("delivery.min_days") value=self.min kind="number" disabled=busy error=err(MIN)/>
                <TextField id="method-max" label=t("delivery.max_days") value=self.max kind="number" disabled=busy error=err(MAX)/>
            </div>
            <Checkbox legend=t("delivery.storefront") label=t("delivery.storefront_visible") value=self.visible disabled=busy/>
        }
    }

    fn places(
        self,
        places: Option<Load<Vec<Location>>>,
        store: StoredValue<String>,
        busy: RwSignal<bool>,
    ) -> AnyView {
        let error = error_for(self.errors, "stock_location_ids");
        let message = move || {
            error.get().map(|message| {
                view! {
                    <p class="eu-field-error" id="method-locations-error" role="alert">{message}</p>
                }
            })
        };
        let Some(places) = places else {
            return view! {
                <p class="muted">{t("delivery.locations_hidden")}</p>
                {message}
            }
            .into_any();
        };
        places
            .view_as(
                None,
                t("locations.loading"),
                t("locations.error"),
                move |all: Vec<Location>| {
                    let kept = self.locations.get_untracked();
                    let offered: Vec<Location> = all
                        .into_iter()
                        .filter(|l| l.offers_pickup() || kept.contains(&l.id))
                        .collect();
                    if offered.is_empty() {
                        let href = store.with_value(|s| store_href(s, settings_locations::PAGE));
                        return view! {
                            <EmptyState heading=t("delivery.no_locations") body=t("delivery.no_locations_body")>
                                <a href=href>{t("locations.title")}</a>
                            </EmptyState>
                            {message}
                        }
                        .into_any();
                    }
                    let checks = offered
                        .into_iter()
                        .map(|l| {
                            let label = if l.offers_pickup() {
                                l.name
                            } else {
                                format!("{} ({})", l.name, t("delivery.location_closed"))
                            };
                            let id = StoredValue::new(l.id);
                            view! {
                                <label class="check">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || self.locations.with(|c| id.with_value(|id| c.contains(id)))
                                        on:change=move |event| {
                                            let id = id.get_value();
                                            self.locations.update(|c| {
                                                c.retain(|x| *x != id);
                                                if event_target_checked(&event) {
                                                    c.push(id);
                                                }
                                            });
                                        }
                                    />
                                    <span>{label}</span>
                                </label>
                            }
                        })
                        .collect_view();
                    view! {
                        <fieldset
                            class="plain"
                            disabled=move || busy.get()
                            aria-invalid=move || error.with(Option::is_some).then_some("true")
                            aria-describedby=move || error.with(Option::is_some).then_some("method-locations-error")
                        >
                            <legend class="small">{t("delivery.locations")}</legend>
                            <div class="checks">{checks}</div>
                            {message}
                        </fieldset>
                    }
                    .into_any()
                },
            )
            .into_any()
    }
}

/// The stock locations a pickup method can use, when the caller may read stock.
fn pickup_places(api: StoreClient, readable: bool) -> Option<Load<Vec<Location>>> {
    readable.then(|| {
        load_with(api, |api| async move {
            settings_locations::all_locations(&api).await
        })
    })
}

pub fn settings_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let groups: Vec<_> = [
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
                (Route::Delivery, PAGE, t("delivery.title")),
                (
                    Route::StockLocations,
                    settings_locations::PAGE,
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
            ],
        ),
    ]
    .into_iter()
    .filter_map(|(group, entries)| {
        let links: Vec<_> = entries
            .into_iter()
            .filter(|(route, ..)| route.allowed(&tenant.permissions))
            .map(|(_, path, label)| {
                let href = tenant.href(path);
                view! { <li><a href=href>{label}</a></li> }
            })
            .collect();
        (!links.is_empty()).then(|| {
            view! {
                <Card title=group>
                    <ul class="store-list">{links}</ul>
                </Card>
            }
        })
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

pub fn zone_rows(rows: Vec<Zone>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|zone| {
            let link = href(&format!("{PAGE}?zone={}", encode(&zone.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{zone.name}</a></td>
                    <td class="wrap">{zone.members.join(", ")}</td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=vec![t("col.name"), t("delivery.countries")]>{body}</Table> }
}

pub fn method_rows(rows: Vec<Method>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|method| {
            let kind = type_label(&method.fulfillment_type);
            if method.digital() || !method.editable {
                return view! {
                    <tr>
                        <td class="wrap">
                            <div class="line">
                                <strong>{method.name.clone()}</strong>
                                {method.digital().then(|| view! { <span class="eu-label">{t("delivery.digital_note")}</span> })}
                            </div>
                        </td>
                        <td>{kind}</td>
                        <td>{t("options.none")}</td>
                        <td>{method.rate()}</td>
                        <td>{t("options.none")}</td>
                        <td>{t("delivery.read_only")}</td>
                    </tr>
                }
                .into_any();
            }
            let link = href(&format!("{PAGE}/methods/{}", encode(&method.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{method.name.clone()}</a></td>
                    <td>{kind}</td>
                    <td><span class="clamp">{method.zone()}</span></td>
                    <td>{method.rate()}</td>
                    <td class="num">{method.transit()}</td>
                    <td>{method.visibility()}</td>
                </tr>
            }
            .into_any()
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("col.name"),
            t("delivery.type"),
            t("delivery.zone"),
            t("delivery.rate"),
            t("delivery.transit"),
            t("delivery.storefront"),
        ]>{body}</Table>
    }
}

#[derive(Clone, PartialEq)]
enum Panel {
    NewZone,
    Zone(String),
    NewMethod,
}

#[derive(Clone, Copy)]
struct Delivery {
    api: StoredValue<StoreClient>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    zones: Load<Vec<Zone>>,
    methods: Option<Load<Vec<Method>>>,
    panel: Memo<Option<Panel>>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    writes_zones: bool,
    reads_stock: bool,
}

impl Delivery {
    fn href(self, path: &str) -> String {
        self.store.with_value(|s| store_href(s, path))
    }

    fn close(self) {
        let href = self.href(PAGE);
        self.nav.with_value(|ctx| ctx.navigate(href));
    }

    fn close_button(self) -> impl IntoView {
        view! {
            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.close())>
                {t("common.close_form")}
            </Button>
        }
    }

    /// Runs one write at a time, then refreshes both lists and closes the form.
    fn run(self, done: String, write: impl Future<Output = bool> + 'static) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.notice.set(None);
        let opened = self.panel.get_untracked();
        spawn_write(async move {
            let ok = write.await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            if ok {
                self.notice.set(Some(done));
                self.zones.reload();
                if let Some(methods) = self.methods {
                    methods.reload();
                }
                if self.panel.get_untracked() == opened {
                    self.close();
                }
            }
        });
    }

    fn zone_form(self, zone: Option<Zone>) -> AnyView {
        let id = StoredValue::new(zone.as_ref().map(|z| z.id.clone()));
        if !self.writes_zones {
            let Some(zone) = zone else {
                return ().into_any();
            };
            return view! {
                <dl class="totals">
                    <div><dt class="eu-label">{t("col.name")}</dt><dd class="breakable">{zone.name}</dd></div>
                    <div><dt class="eu-label">{t("delivery.countries")}</dt><dd class="breakable">{zone.members.join(", ")}</dd></div>
                </dl>
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        let form = ZoneForm::new(zone.as_ref());
        let confirm = RwSignal::new(false);
        let busy = self.busy;
        let (label, pending) = if zone.is_some() {
            (t("delivery.save_zone"), t("delivery.saving_zone"))
        } else {
            (t("delivery.create_zone"), t("delivery.creating_zone"))
        };
        let on_delete = Callback::new(move |()| {
            let Some(id) = id.get_value() else { return };
            let api = self.api.get_value();
            self.run(t("delivery.zone_deleted").into(), async move {
                form.error.set(None);
                match Call::new("DELETE", format!("/delivery_zones/{}", encode(&id)), None)
                    .send::<Value>(&api)
                    .await
                {
                    Ok(_) => true,
                    Err(err) => {
                        form.error.try_set(Some(delivery_error(
                            &err,
                            t("delivery.zone_delete_error"),
                            &[],
                        )));
                        false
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
                    let (api, id) = (self.api.get_value(), id.get_value());
                    self.run(saved(t("delivery.zone_record")), async move {
                        form.submit(&api, id.as_deref()).await.is_some()
                    });
                }
            >
                <Banner message=form.error/>
                <Show when=move || form.name.with(String::is_empty) && form.members.with(String::is_empty)>
                    <p class="eu-label">{t("delivery.zone_help")}</p>
                </Show>
                <div class="pair">
                    <TextField id="zone-name" label=t("delivery.zone_name") value=form.name disabled=busy error=error_for(form.errors, "name")/>
                    <TextField id="zone-members" label=t("delivery.members") value=form.members disabled=busy error=error_for(form.errors, "members")/>
                </div>
                <div class="actions">
                    {self.close_button()}
                    <Button submit=true loading=busy>
                        {move || if busy.get() { pending } else { label }}
                    </Button>
                </div>
            </form>
            {zone.is_some().then(|| view! {
                <div class="divider">
                    <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| confirm.set(true))>
                        {t("delivery.delete_zone")}
                    </Button>
                </div>
                <ConfirmDialog
                    open=confirm
                    title=t("delivery.delete_zone")
                    message=t("delivery.delete_zone_confirm")
                    confirm_label=t("delivery.delete_zone")
                    dismiss_label=t("delivery.keep_zone")
                    destructive=true
                    on_confirm=on_delete
                />
            })}
        }
        .into_any()
    }

    fn panel_view(self, panel: Panel) -> AnyView {
        let busy = self.busy;
        match panel {
            Panel::NewZone => {
                view! { <Card title=t("delivery.create_zone")>{self.zone_form(None)}</Card> }
                    .into_any()
            }
            Panel::Zone(id) => {
                let zone = load_with(self.api.get_value(), move |api| {
                    let path = format!("/delivery_zones/{}", encode(&id));
                    async move { api.get::<Zone>(&path).await }
                });
                let title = if self.writes_zones {
                    t("delivery.edit_zone")
                } else {
                    t("delivery.zone_record")
                };
                view! {
                    <Card title=title>
                        {zone.record_as(t("delivery.zone_loading"), t("delivery.zone_error"), move |zone: Zone| self.zone_form(Some(zone)))}
                        <Show when=move || !zone.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
            Panel::NewMethod => {
                let setup = load_with(self.api.get_value(), |api| async move {
                    let currency = api::context(&api).await?.default_currency;
                    Ok((currency, zones(&api).await?))
                });
                let form = MethodForm::new(None);
                let places = pickup_places(self.api.get_value(), self.reads_stock);
                view! {
                    <Card title=t("delivery.create_method")>
                        {setup.view_as(None, t("delivery.method_loading"), t("delivery.zones_error"), move |(currency, zones): (String, Vec<Zone>)| view! {
                            <form
                                class="stack"
                                aria-label=t("delivery.create_method")
                                novalidate
                                on:submit=move |event| {
                                    event.prevent_default();
                                    let api = self.api.get_value();
                                    self.run(saved(t("delivery.method_record")), async move {
                                        form.submit(&api, None).await.is_some()
                                    });
                                }
                            >
                                {form.fields(zones, places, self.store.get_value(), &currency, busy)}
                                <div class="actions">
                                    {self.close_button()}
                                    <Button submit=true loading=busy>
                                        {move || if busy.get() { t("delivery.creating_method") } else { t("delivery.create_method") }}
                                    </Button>
                                </div>
                            </form>
                        })}
                        <Show when=move || !setup.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
        }
    }
}

pub fn delivery_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writes_zones = tenant.permissions.can("write_settings");
    let writes_methods = tenant.permissions.can("write_delivery_methods");
    let query = use_query_map();
    let deleted = take_flag("deleted");
    let panel = Memo::new(move |_| {
        query.with(|q| match q.get("zone").filter(|z| !z.is_empty()) {
            Some(zone) if zone == "new" => writes_zones.then_some(Panel::NewZone),
            Some(zone) => Some(Panel::Zone(zone)),
            None => (writes_methods && q.get("new").is_some()).then_some(Panel::NewMethod),
        })
    });
    let permissions = tenant.permissions.clone();
    let methods = permissions.can("read_delivery_methods").then(|| {
        load_with(tenant.api.clone(), move |api| {
            let permissions = permissions.clone();
            async move { Ok(methods(&api, &permissions).await?.unwrap_or_default()) }
        })
    });
    let page = Delivery {
        api: StoredValue::new(tenant.api.clone()),
        nav: StoredValue::new(ctx),
        store: StoredValue::new(tenant.api.store_id().to_owned()),
        zones: load_with(tenant.api.clone(), |api| async move { zones(&api).await }),
        methods,
        panel,
        busy: RwSignal::new(false),
        notice: RwSignal::new(deleted.then(|| t("delivery.method_deleted").into())),
        writes_zones,
        reads_stock: tenant.permissions.can("read_stock"),
    };
    Effect::new(move |_| {
        if panel.with(Option::is_some) {
            page.notice.set(None);
        }
    });
    let href = move |path: &str| page.href(path);
    let closed = move || panel.with(Option::is_none);
    let new_zone = move || {
        view! { <LinkButton href=href(&format!("{PAGE}?zone=new")) label=t("delivery.create_zone") outline=true/> }
    };
    let new_method = move || {
        view! { <LinkButton href=href(&format!("{PAGE}?new")) label=t("delivery.create_method")/> }
    };
    let zone_shown = header_action(page.zones, writes_zones);
    let method_shown = methods.map(|list| header_action(list, writes_methods));
    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("delivery.title")>
                {move || (closed() && zone_shown.get()).then(new_zone)}
                {move || (closed() && method_shown.is_some_and(|s| s.get())).then(new_method)}
            </Header>
            <Banner message=page.notice tone="success"/>
            {move || panel.get().map(|panel| page.panel_view(panel))}
            {methods.map(|list| view! {
                <Card title=t("delivery.methods")>
                    {list.view_as(Some(6), t("delivery.methods_loading"), t("delivery.methods_error"), move |rows: Vec<Method>| {
                        if rows.is_empty() {
                            return view! {
                                <EmptyState heading=t("delivery.methods_empty") body=t("delivery.methods_empty_body")>
                                    {move || (writes_methods && closed()).then(new_method)}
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
                </Card>
            })}
            <Card title=t("delivery.zones")>
                {page.zones.view_as(Some(2), t("delivery.zones_loading"), t("delivery.zones_error"), move |rows: Vec<Zone>| {
                    if rows.is_empty() {
                        return view! {
                            <EmptyState heading=t("delivery.zones_empty") body=t("delivery.zones_empty_body")>
                                {move || (writes_zones && closed()).then(new_zone)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(rows.len())}</p>
                        {zone_rows(rows, &href)}
                    }
                    .into_any()
                })}
            </Card>
        </div>
    }
}

/// The read-only values of a delivery method.
pub fn method_details(method: &Method) -> impl IntoView + use<> {
    details(method, &[])
}

fn details(method: &Method, places: &[Location]) -> impl IntoView + use<> {
    let row = |label: &'static str, value: AnyView| {
        view! { <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div> }
    };
    let digital = method.digital();
    let pickup = method.pickup();
    let names: Vec<&str> = places
        .iter()
        .filter(|l| method.stock_location_ids.contains(&l.id))
        .map(|l| l.name.as_str())
        .collect();
    let at = if names.is_empty() {
        items(method.stock_location_ids.len())
    } else {
        names.join(", ")
    };
    view! {
        {digital.then(|| view! { <p class="muted">{t("delivery.digital_note")}</p> })}
        <dl class="totals">
            {row(t("delivery.type"), type_label(&method.fulfillment_type).into_any())}
            {(!digital && !pickup).then(|| row(t("delivery.zone"), method.zone().into_any()))}
            {pickup.then(|| row(t("delivery.locations"), at.into_any()))}
            {row(t("delivery.rate"), method.rate())}
            {(!digital).then(|| row(t("delivery.transit"), method.transit().into_any()))}
            {(!digital).then(|| row(t("delivery.storefront"), method.visibility().into_any()))}
        </dl>
    }
}

pub fn method_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let id = ctx.id.clone().unwrap_or_default();
    let permissions = tenant.permissions.clone();
    let detail = {
        let permissions = permissions.clone();
        load_with(tenant.api.clone(), move |api| {
            let path = format!("/delivery_methods/{}", encode(&id));
            let permissions = permissions.clone();
            async move {
                let method = api.get::<Method>(&path).await?;
                let zones = if method.can_edit(&permissions) {
                    zones(&api).await?
                } else {
                    Vec::new()
                };
                Ok((method, zones))
            }
        })
    };
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let back = tenant.href(PAGE);
    let deleted = StoredValue::new(tenant.href(&format!("{PAGE}?deleted")));
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    view! {
        <div class="stack page">
            <a href=back class="back">{t("delivery.back")}</a>
            {detail.record_as(t("delivery.method_loading"), t("delivery.method_error"), move |(method, zones): (Method, Vec<Zone>)| {
                let readable = permissions.can("read_stock");
                let named = move |places: Option<Load<Vec<Location>>>, method: &Method| {
                    let all = places
                        .and_then(|p| p.state.with(|s| s.as_ref().and_then(|r| r.as_ref().ok().cloned())))
                        .unwrap_or_default();
                    details(method, &all)
                };
                if !method.can_edit(&permissions) {
                    let places = pickup_places(api.get_value(), readable && method.pickup());
                    return view! {
                        <header class="page-header"><h1>{method.name.clone()}</h1></header>
                        <Card title=t("delivery.method_record")>{move || named(places, &method)}</Card>
                    }
                    .into_any();
                }
                let places = pickup_places(api.get_value(), readable);
                let form = MethodForm::new(Some(&method));
                let current = RwSignal::new(method.clone());
                let busy = RwSignal::new(false);
                let deleting = RwSignal::new(false);
                let notice = RwSignal::new(None::<String>);
                let confirm = RwSignal::new(false);
                let id = StoredValue::new(method.id.clone());
                let on_delete = Callback::new(move |()| {
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    deleting.set(true);
                    notice.set(None);
                    form.error.set(None);
                    let (api, id) = (api.get_value(), id.get_value());
                    spawn_write(async move {
                        let result = Call::new("DELETE", format!("/delivery_methods/{}", encode(&id)), None)
                            .send::<Value>(&api)
                            .await;
                        if busy.is_disposed() {
                            return;
                        }
                        busy.set(false);
                        deleting.set(false);
                        match result {
                            Ok(_) => nav.with_value(|ctx| ctx.navigate(deleted.get_value())),
                            Err(err) => form.error.set(Some(delivery_error(&err, t("delivery.method_delete_error"), &[]))),
                        }
                    });
                });
                let saving = Signal::derive(move || busy.get() && !deleting.get());
                view! {
                    <form
                        class="stack"
                        aria-label=t("delivery.save_method")
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            if busy.get_untracked() {
                                return;
                            }
                            busy.set(true);
                            notice.set(None);
                            let (api, id) = (api.get_value(), id.get_value());
                            spawn_write(async move {
                                let next = form.submit(&api, Some(&id)).await;
                                if busy.is_disposed() {
                                    return;
                                }
                                busy.set(false);
                                if let Some(next) = next {
                                    current.set(next);
                                    notice.set(Some(saved(t("delivery.method_record"))));
                                }
                            });
                        }
                    >
                        <header class="page-header">
                            <h1>{move || current.with(|m| m.name.clone())}</h1>
                            <div class="actions">
                                <Button submit=true disabled=busy loading=saving>
                                    {move || if saving.get() { t("delivery.saving_method") } else { t("delivery.save_method") }}
                                </Button>
                            </div>
                        </header>
                        <Banner message=notice tone="success"/>
                        <div class="editor">
                            <div class="stack">
                                <Card title=t("delivery.method_record")>
                                    {form.fields(zones, places, store.get_value(), &method.calculator.currency, busy)}
                                </Card>
                            </div>
                            <div class="stack">
                                <Card title=t("card.status")>
                                    {move || current.with(|m| named(places, m))}
                                    <div class="divider">
                                        <Button variant=ButtonVariant::Destructive disabled=busy loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                                            {t("delivery.delete_method")}
                                        </Button>
                                    </div>
                                </Card>
                            </div>
                        </div>
                    </form>
                    <ConfirmDialog
                        open=confirm
                        title=t("delivery.delete_method")
                        message=t("delivery.delete_method_confirm")
                        confirm_label=t("delivery.delete_method")
                        dismiss_label=t("delivery.keep_method")
                        destructive=true
                        on_confirm=on_delete
                    />
                }
                .into_any()
            })}
        </div>
    }
}
