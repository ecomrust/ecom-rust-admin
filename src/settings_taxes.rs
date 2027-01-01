//! Tax mode, tax categories, and tax rates.

use ecom_dashboard_core::{ClientError, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, Page, encode, optional, page_path};
use crate::inventory::{invalid, list_action, saved};
use crate::locale::{items, t};
use crate::product_form::is_price;
use crate::products::{header_action, load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, Checkbox, Choices, EmptyState, Fields, Header, LinkButton, Load, Pager,
    Select, error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/taxes";
const EXCLUSIVE: &str = "exclusive";
const INCLUSIVE: &str = "inclusive";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Market {
    pub id: String,
    pub is_default: bool,
    pub tax_inclusive: bool,
    pub default_country_code: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaxCategory {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaxRate {
    pub id: String,
    pub name: String,
    pub rate: String,
    pub tax_category_id: String,
    pub country_code: Option<String>,
    pub state_code: Option<String>,
    pub show_rate_in_label: bool,
}

/// Moves the decimal point of a non-negative decimal by `places`, right when positive.
fn shift(value: &str, places: i32) -> Option<String> {
    let value = value.trim();
    if !is_price(value) {
        return None;
    }
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let mut digits = format!("{whole}{fraction}");
    let mut point = whole.len() as i32 + places;
    if point < 0 {
        digits.insert_str(0, &"0".repeat(-point as usize));
        point = 0;
    }
    let point = point as usize;
    if point > digits.len() {
        digits.push_str(&"0".repeat(point - digits.len()));
    }
    let whole = digits[..point].trim_start_matches('0');
    let fraction = digits[point..].trim_end_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    Some(if fraction.is_empty() {
        whole.to_owned()
    } else {
        format!("{whole}.{fraction}")
    })
}

/// A typed percentage such as `8.25` as the fraction the kernel stores, such as `0.0825`.
pub fn fraction(percent: &str) -> Option<String> {
    let rate = shift(percent, -2)?;
    let (whole, decimals) = rate.split_once('.').unwrap_or((&rate, ""));
    // shortcut: the kernel reads at most four decimals of a fraction, until it accepts five.
    (whole.len() <= 3 && decimals.len() <= 4).then_some(rate)
}

/// A stored fraction as a percentage.
pub fn percent(rate: &str) -> String {
    shift(rate, 2).unwrap_or_else(|| rate.to_owned())
}

pub async fn default_market(api: &StoreClient) -> Result<Market, ClientError> {
    api::list::<Market>(api, "/markets")
        .await?
        .into_iter()
        .find(|m| m.is_default)
        .ok_or_else(|| ClientError::Decode("no default market".into()))
}

/// Every tax category of the store.
pub async fn categories(api: &StoreClient) -> Result<Vec<TaxCategory>, ClientError> {
    let mut all = Vec::new();
    let mut cursor = String::new();
    loop {
        let page: Page<TaxCategory> = api
            .get(&format!("/tax_categories?limit=100{cursor}"))
            .await?;
        all.extend(page.data);
        match page.meta.next_cursor {
            Some(next) => cursor = format!("&cursor={}", encode(&next)),
            None => return Ok(all),
        }
    }
}

/// The non-default categories as select options; the blank option stands for the default.
pub fn category_options(rows: &[TaxCategory]) -> Vec<(String, String)> {
    rows.iter()
        .filter(|c| !c.is_default)
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect()
}

fn category_name(rows: &[TaxCategory], id: &str) -> String {
    rows.iter()
        .find(|c| c.id == id)
        .map(|c| c.name.clone())
        .unwrap_or_default()
}

pub fn tax_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("name_taken", t("error.name_taken")),
        (
            "cannot_delete_default_tax_category",
            t("error.cannot_delete_default_tax_category"),
        ),
        (
            "tax_category_default_required",
            t("error.tax_category_default_required"),
        ),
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
    banner.try_set(Some(tax_error(err, message, shown)));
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

#[derive(Clone, Copy)]
pub struct ModeForm {
    pub mode: RwSignal<String>,
    pub error: RwSignal<Option<String>>,
}

fn mode_of(inclusive: bool) -> &'static str {
    if inclusive { INCLUSIVE } else { EXCLUSIVE }
}

impl ModeForm {
    pub fn new(market: &Market) -> Self {
        Self {
            mode: RwSignal::new(mode_of(market.tax_inclusive).to_owned()),
            error: RwSignal::new(None),
        }
    }

    pub async fn submit(self, api: &StoreClient, id: &str) -> Option<Market> {
        self.error.set(None);
        let inclusive = self.mode.get_untracked() == INCLUSIVE;
        let call = save_call("/markets", Some(id), json!({ "tax_inclusive": inclusive }));
        match call.send::<Market>(api).await {
            Ok(market) => {
                self.mode.try_set(mode_of(market.tax_inclusive).to_owned());
                Some(market)
            }
            Err(err) => {
                let message = if err.status() == Some(401) {
                    t("error.session")
                } else {
                    t("taxes.mode_save_error")
                };
                self.error.try_set(Some(message.into()));
                None
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct CategoryForm {
    pub name: RwSignal<String>,
    pub default: RwSignal<bool>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    saved: StoredValue<Option<TaxCategory>>,
}

impl CategoryForm {
    pub fn new(category: Option<&TaxCategory>) -> Self {
        let form = Self::default();
        if let Some(category) = category {
            form.name.set(category.name.clone());
            form.default.set(category.is_default);
            form.saved.set_value(Some(category.clone()));
        }
        form
    }

    pub async fn submit(self, api: &StoreClient, id: Option<&str>) -> Option<TaxCategory> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let mut found = Fields::new();
        check_name(&name, &mut found);
        let message = t("taxes.category_save_error");
        if invalid(self.errors, self.error, found, message) {
            return None;
        }
        let default = self.default.get_untracked();
        let before = self.saved.get_value();
        let mut body = json!({});
        // An edit sends only what changed, leaving the other stored values alone.
        if before.as_ref().is_none_or(|c| c.name != name) {
            body["name"] = json!(name);
        }
        if before.as_ref().is_none_or(|c| c.is_default != default) {
            body["is_default"] = json!(default);
        }
        match save_call("/tax_categories", id, body).send(api).await {
            Ok(category) => Some(category),
            Err(err) => {
                fail(&err, self.errors, self.error, message, &["name"]);
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct RateForm {
    pub name: RwSignal<String>,
    pub percent: RwSignal<String>,
    pub category: RwSignal<String>,
    pub country: RwSignal<String>,
    pub state: RwSignal<String>,
    pub show_rate: RwSignal<bool>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    default_category: StoredValue<Option<String>>,
    saved: StoredValue<Option<TaxRate>>,
}

impl RateForm {
    pub fn new(rate: Option<&TaxRate>, categories: &[TaxCategory], country: &str) -> Self {
        let default = categories
            .iter()
            .find(|c| c.is_default)
            .map(|c| c.id.clone());
        let form = Self {
            name: RwSignal::new(String::new()),
            percent: RwSignal::new(String::new()),
            category: RwSignal::new(String::new()),
            country: RwSignal::new(country.to_owned()),
            state: RwSignal::new(String::new()),
            show_rate: RwSignal::new(true),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            default_category: StoredValue::new(default.clone()),
            saved: StoredValue::new(rate.cloned()),
        };
        if let Some(rate) = rate {
            form.name.set(rate.name.clone());
            form.percent.set(percent(&rate.rate));
            if default.as_ref() != Some(&rate.tax_category_id) {
                form.category.set(rate.tax_category_id.clone());
            }
            form.country
                .set(rate.country_code.clone().unwrap_or_default());
            form.state.set(rate.state_code.clone().unwrap_or_default());
            form.show_rate.set(rate.show_rate_in_label);
        }
        form
    }

    pub fn call(self, id: Option<&str>) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let name = self.name.get_untracked().trim().to_owned();
        let rate = fraction(&self.percent.get_untracked());
        let country = self.country.get_untracked().trim().to_ascii_uppercase();
        let state = if country.is_empty() {
            String::new()
        } else {
            self.state.get_untracked().trim().to_uppercase()
        };
        let mut found = Fields::new();
        check_name(&name, &mut found);
        if rate.is_none() {
            found.insert("rate".into(), t("taxes.percent_invalid").into());
        }
        if !country.is_empty()
            && (country.len() != 2 || !country.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            found.insert("country_code".into(), t("taxes.country_invalid").into());
        }
        if state.chars().count() > 64 {
            found.insert("state_code".into(), t("taxes.state_invalid").into());
        }
        if invalid(self.errors, self.error, found, t("taxes.rate_save_error")) {
            return None;
        }
        let chosen = self.category.get_untracked();
        let category = optional(&chosen)
            .map(str::to_owned)
            .or_else(|| self.default_category.get_value());
        let mut body = json!({
            "name": name,
            "rate": rate,
            "tax_category_id": category,
            "country_code": optional(&country),
            "state_code": optional(&state),
            "show_rate_in_label": self.show_rate.get_untracked(),
        });
        if let Some(before) = self.saved.get_value() {
            let stored = json!({
                "name": before.name,
                "rate": before.rate,
                "tax_category_id": before.tax_category_id,
                "country_code": before.country_code,
                "state_code": before.state_code,
                "show_rate_in_label": before.show_rate_in_label,
            });
            // An edit sends only what changed, leaving the other stored values alone.
            if let Some(fields) = body.as_object_mut() {
                fields.retain(|key, value| stored[key.as_str()] != *value);
            }
        }
        Some(save_call("/tax_rates", id, body))
    }

    pub async fn submit(self, api: &StoreClient, id: Option<&str>) -> Option<TaxRate> {
        let call = self.call(id)?;
        match call.send(api).await {
            Ok(rate) => Some(rate),
            Err(err) => {
                fail(
                    &err,
                    self.errors,
                    self.error,
                    t("taxes.rate_save_error"),
                    &[
                        "name",
                        "rate",
                        "tax_category_id",
                        "country_code",
                        "state_code",
                    ],
                );
                None
            }
        }
    }
}

pub fn category_rows(
    rows: Vec<TaxCategory>,
    href: &dyn Fn(&str) -> String,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|c| {
            let link = href(&format!("{PAGE}?tax_category={}", encode(&c.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{c.name}</a></td>
                    <td>{c.is_default.then(|| view! { <Badge status=t("taxes.default_col")/> })}</td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=vec![t("col.name"), t("taxes.default_col")]>{body}</Table> }
}

pub fn rate_rows(
    rows: Vec<TaxRate>,
    categories: &[TaxCategory],
    href: &dyn Fn(&str) -> String,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|r| {
            let link = href(&format!("{PAGE}?tax_rate={}", encode(&r.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{r.name}</a></td>
                    <td class="num">{percent(&r.rate)} "%"</td>
                    <td><span class="clamp">{category_name(categories, &r.tax_category_id)}</span></td>
                    <td>{r.country_code.unwrap_or_else(|| t("delivery.everywhere").into())}</td>
                    <td><span class="clamp">{r.state_code.unwrap_or_else(|| t("options.none").into())}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("col.name"),
            t("taxes.percent"),
            t("taxes.category_col"),
            t("taxes.country_col"),
            t("taxes.state_col"),
        ]>{body}</Table>
    }
}

fn details(rows: Vec<(&'static str, String)>) -> impl IntoView + use<> {
    view! {
        <dl class="totals">
            {rows
                .into_iter()
                .map(|(label, value)| view! {
                    <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div>
                })
                .collect_view()}
        </dl>
    }
}

#[derive(Clone, PartialEq)]
enum Panel {
    Category(Option<String>),
    Rate(Option<String>),
}

/// What a delete control on an editor does.
struct Removal {
    path: String,
    label: &'static str,
    message: &'static str,
    keep: &'static str,
    done: &'static str,
    failure: &'static str,
}

#[derive(Clone, Copy)]
struct Taxes {
    api: StoredValue<StoreClient>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    market: Load<Market>,
    categories: Load<Vec<TaxCategory>>,
    rates: Load<Page<TaxRate>>,
    cursor: RwSignal<Option<String>>,
    panel: Memo<Option<Panel>>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    writable: bool,
}

impl Taxes {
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
                self.categories.reload();
                self.rates.restart(self.cursor);
                if self.panel.get_untracked() == opened {
                    self.close();
                }
            }
        });
    }

    fn removal(
        self,
        removal: Removal,
        deleting: RwSignal<bool>,
        error: RwSignal<Option<String>>,
    ) -> impl IntoView + use<> {
        let confirm = RwSignal::new(false);
        let Removal {
            path,
            label,
            message,
            keep,
            done,
            failure,
        } = removal;
        let path = StoredValue::new(path);
        let on_delete = Callback::new(move |()| {
            if self.busy.get_untracked() {
                return;
            }
            deleting.set(true);
            let (api, path) = (self.api.get_value(), path.get_value());
            self.run(done.into(), async move {
                error.set(None);
                let result = Call::new("DELETE", path, None).send::<Value>(&api).await;
                deleting.try_set(false);
                match result {
                    Ok(_) => true,
                    Err(err) => {
                        error.try_set(Some(tax_error(&err, failure, &[])));
                        false
                    }
                }
            });
        });
        view! {
            <div class="stack divider">
                <Banner message=error/>
                <div>
                    <Button variant=ButtonVariant::Destructive disabled=self.busy loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                        {label}
                    </Button>
                </div>
            </div>
            <ConfirmDialog
                open=confirm
                title=label
                message=message
                confirm_label=label
                dismiss_label=keep
                destructive=true
                on_confirm=on_delete
            />
        }
    }

    fn footer(
        self,
        label: &'static str,
        pending: &'static str,
        deleting: RwSignal<bool>,
    ) -> impl IntoView + use<> {
        let saving = Signal::derive(move || self.busy.get() && !deleting.get());
        view! {
            <div class="actions">
                {self.close_button()}
                <Button submit=true disabled=self.busy loading=saving>
                    {move || if saving.get() { pending } else { label }}
                </Button>
            </div>
        }
    }

    fn category_form(self, category: Option<TaxCategory>) -> AnyView {
        let is_default = category.as_ref().is_some_and(|c| c.is_default);
        if !self.writable {
            let Some(c) = category else {
                return ().into_any();
            };
            return view! {
                {details(vec![
                    (t("col.name"), c.name),
                    (t("taxes.default_col"), t(if c.is_default { "taxes.yes" } else { "taxes.no" }).into()),
                ])}
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        let editing = category.is_some();
        let form = CategoryForm::new(category.as_ref());
        let id = StoredValue::new(category.map(|c| c.id));
        let busy = self.busy;
        let deleting = RwSignal::new(false);
        let delete_error = RwSignal::new(None::<String>);
        let (label, pending) = if editing {
            (t("taxes.save_category"), t("taxes.saving_category"))
        } else {
            (t("taxes.create_category"), t("taxes.creating_category"))
        };
        let removal = id.get_value().filter(|_| !is_default).map(|id| {
            self.removal(
                Removal {
                    path: format!("/tax_categories/{}", encode(&id)),
                    label: t("taxes.delete_category"),
                    message: t("taxes.delete_category_confirm"),
                    keep: t("taxes.keep_category"),
                    done: t("taxes.category_deleted"),
                    failure: t("taxes.category_delete_error"),
                },
                deleting,
                delete_error,
            )
        });
        view! {
            <form
                class="stack"
                aria-label=label
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    let (api, id) = (self.api.get_value(), id.get_value());
                    self.run(saved(t("taxes.category_record")), async move {
                        delete_error.set(None);
                        form.submit(&api, id.as_deref()).await.is_some()
                    });
                }
            >
                <Banner message=form.error/>
                <Show when=move || !editing && form.name.with(String::is_empty)>
                    <p class="eu-label">{t("taxes.category_help")}</p>
                </Show>
                <TextField id="tax-category-name" label=t("taxes.category_name") value=form.name disabled=busy error=error_for(form.errors, "name")/>
                {if is_default {
                    view! { <p class="eu-label">{t("error.cannot_delete_default_tax_category")}</p> }.into_any()
                } else {
                    view! { <Checkbox legend=t("taxes.default_col") label=t("taxes.make_default") value=form.default disabled=busy/> }.into_any()
                }}
                {self.footer(label, pending, deleting)}
            </form>
            {removal}
        }
        .into_any()
    }

    fn rate_form(
        self,
        rate: Option<TaxRate>,
        categories: Vec<TaxCategory>,
        country: String,
    ) -> AnyView {
        if !self.writable {
            let Some(r) = rate else { return ().into_any() };
            return view! {
                {details(vec![
                    (t("col.name"), r.name),
                    (t("taxes.percent"), format!("{}%", percent(&r.rate))),
                    (t("taxes.category_col"), category_name(&categories, &r.tax_category_id)),
                    (t("taxes.country_col"), r.country_code.unwrap_or_else(|| t("delivery.everywhere").into())),
                    (t("taxes.state_col"), r.state_code.unwrap_or_else(|| t("options.none").into())),
                ])}
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        let editing = rate.is_some();
        let form = RateForm::new(rate.as_ref(), &categories, &country);
        let id = StoredValue::new(rate.map(|r| r.id));
        let busy = self.busy;
        let deleting = RwSignal::new(false);
        let delete_error = RwSignal::new(None::<String>);
        let (label, pending) = if editing {
            (t("taxes.save_rate"), t("taxes.saving_rate"))
        } else {
            (t("taxes.create_rate"), t("taxes.creating_rate"))
        };
        let err = move |key: &'static str| error_for(form.errors, key);
        let no_state =
            Signal::derive(move || busy.get() || form.country.with(|c| c.trim().is_empty()));
        let removal = id.get_value().map(|id| {
            self.removal(
                Removal {
                    path: format!("/tax_rates/{}", encode(&id)),
                    label: t("taxes.delete_rate"),
                    message: t("taxes.delete_rate_confirm"),
                    keep: t("taxes.keep_rate"),
                    done: t("taxes.rate_deleted"),
                    failure: t("taxes.rate_delete_error"),
                },
                deleting,
                delete_error,
            )
        });
        view! {
            <form
                class="stack"
                aria-label=label
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    let (api, id) = (self.api.get_value(), id.get_value());
                    self.run(saved(t("taxes.rate_record")), async move {
                        delete_error.set(None);
                        form.submit(&api, id.as_deref()).await.is_some()
                    });
                }
            >
                <Banner message=form.error/>
                <Show when=move || !editing && form.name.with(String::is_empty) && form.percent.with(String::is_empty)>
                    <p class="eu-label">{t("taxes.rate_help")}</p>
                </Show>
                <div class="pair">
                    <TextField id="tax-rate-name" label=t("taxes.rate_name") value=form.name disabled=busy error=err("name")/>
                    <TextField id="tax-rate-percent" label=t("taxes.percent") value=form.percent disabled=busy error=err("rate")/>
                </div>
                <Select
                    id="tax-rate-category"
                    label=t("taxes.category_record")
                    value=form.category
                    options=category_options(&categories)
                    blank=t("taxes.default_category")
                    disabled=busy
                    error=err("tax_category_id")
                />
                <div class="pair">
                    <TextField id="tax-rate-country" label=t("taxes.country") value=form.country disabled=busy error=err("country_code")/>
                    <TextField id="tax-rate-state" label=t("taxes.state") value=form.state disabled=no_state error=err("state_code")/>
                </div>
                <p class="eu-label">{t("taxes.country_help")}</p>
                <Checkbox legend=t("taxes.label") label=t("taxes.show_rate") value=form.show_rate disabled=busy/>
                {self.footer(label, pending, deleting)}
            </form>
            {removal}
        }
        .into_any()
    }

    fn panel_view(self, panel: Panel) -> AnyView {
        match panel {
            Panel::Category(None) => {
                view! { <Card title=t("taxes.create_category")>{self.category_form(None)}</Card> }
                    .into_any()
            }
            Panel::Category(Some(id)) => {
                let category = load_with(self.api.get_value(), move |api| {
                    let path = format!("/tax_categories/{}", encode(&id));
                    async move { api.get::<TaxCategory>(&path).await }
                });
                let title = if self.writable {
                    t("taxes.edit_category")
                } else {
                    t("taxes.category_record")
                };
                view! {
                    <Card title=title>
                        {category.record_as(t("taxes.category_loading"), t("taxes.category_error"), move |c: TaxCategory| self.category_form(Some(c)))}
                        <Show when=move || !category.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
            Panel::Rate(id) => {
                let title = match (&id, self.writable) {
                    (None, _) => t("taxes.create_rate"),
                    (Some(_), true) => t("taxes.edit_rate"),
                    (Some(_), false) => t("taxes.rate_record"),
                };
                let setup = load_with(self.api.get_value(), move |api| {
                    let id = id.clone();
                    async move {
                        let (rate, country) = match id {
                            Some(id) => (
                                Some(
                                    api.get::<TaxRate>(&format!("/tax_rates/{}", encode(&id)))
                                        .await?,
                                ),
                                String::new(),
                            ),
                            None => (None, default_market(&api).await?.default_country_code),
                        };
                        Ok((rate, categories(&api).await?, country))
                    }
                });
                view! {
                    <Card title=title>
                        {setup.record_as(t("taxes.rate_loading"), t("taxes.rate_error"), move |(rate, categories, country): (Option<TaxRate>, Vec<TaxCategory>, String)| self.rate_form(rate, categories, country))}
                        <Show when=move || !setup.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
        }
    }

    fn mode(self, market: Market) -> AnyView {
        if !self.writable {
            let label = if market.tax_inclusive {
                t("taxes.inclusive")
            } else {
                t("taxes.exclusive")
            };
            return view! { <p>{label}</p> }.into_any();
        }
        let form = ModeForm::new(&market);
        let id = StoredValue::new(market.id);
        let busy = self.busy;
        let saving = RwSignal::new(false);
        view! {
            <form
                class="stack"
                aria-label=t("taxes.save_mode")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    saving.set(true);
                    self.notice.set(None);
                    let (api, id) = (self.api.get_value(), id.get_value());
                    spawn_write(async move {
                        let next = form.submit(&api, &id).await;
                        if busy.is_disposed() {
                            return;
                        }
                        busy.set(false);
                        saving.try_set(false);
                        if let Some(next) = next {
                            self.notice.set(Some(saved(t("taxes.mode"))));
                            self.market.replace(Ok(next));
                        }
                    });
                }
            >
                <Banner message=form.error/>
                <p class="eu-label">{t("taxes.mode_help")}</p>
                <Choices
                    name="tax-mode"
                    legend=t("taxes.mode_legend")
                    value=form.mode
                    choices=vec![(EXCLUSIVE.into(), t("taxes.exclusive").into()), (INCLUSIVE.into(), t("taxes.inclusive").into())]
                    disabled=busy
                />
                <div class="actions">
                    <Button variant=ButtonVariant::Outline submit=true disabled=busy loading=saving>
                        {move || if saving.get() { t("taxes.saving_mode") } else { t("taxes.save_mode") }}
                    </Button>
                </div>
            </form>
        }
        .into_any()
    }
}

pub fn taxes_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_settings");
    let query = use_query_map();
    let panel = Memo::new(move |_| {
        query.with(|q| {
            let pick = |key: &str| {
                let id = q.get(key).filter(|id| !id.is_empty())?;
                if id == "new" {
                    writable.then_some(None)
                } else {
                    Some(Some(id))
                }
            };
            pick("tax_category")
                .map(Panel::Category)
                .or_else(|| pick("tax_rate").map(Panel::Rate))
        })
    });
    let cursor = RwSignal::new(None::<String>);
    let page = Taxes {
        api: StoredValue::new(tenant.api.clone()),
        nav: StoredValue::new(ctx),
        store: StoredValue::new(tenant.api.store_id().to_owned()),
        market: load_with(tenant.api.clone(), |api| async move {
            default_market(&api).await
        }),
        categories: load_with(
            tenant.api.clone(),
            |api| async move { categories(&api).await },
        ),
        rates: load_with(tenant.api.clone(), move |api| {
            let path = page_path("/tax_rates", &[], cursor.get().as_deref());
            async move { api.get::<Page<TaxRate>>(&path).await }
        }),
        cursor,
        panel,
        busy: RwSignal::new(false),
        notice: RwSignal::new(None),
        writable,
    };
    Effect::new(move |_| {
        if panel.with(Option::is_some) {
            page.notice.set(None);
        }
    });
    let href = move |path: &str| page.href(path);
    let closed = move || panel.with(Option::is_none);
    let new_category = move || {
        view! { <LinkButton href=href(&format!("{PAGE}?tax_category=new")) label=t("taxes.create_category") outline=true/> }
    };
    let new_rate = move || {
        view! { <LinkButton href=href(&format!("{PAGE}?tax_rate=new")) label=t("taxes.create_rate")/> }
    };
    let category_shown = header_action(page.categories, writable);
    let rate_shown = list_action(
        page.rates,
        writable,
        Signal::derive(move || cursor.with(Option::is_some)),
    );
    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("taxes.title")>
                {move || (closed() && category_shown.get()).then(new_category)}
                {move || (closed() && rate_shown.get()).then(new_rate)}
            </Header>
            <Banner message=page.notice tone="success"/>
            {move || panel.get().map(|panel| page.panel_view(panel))}
            <Card title=t("taxes.mode")>
                {page.market.view_as(None, t("taxes.mode_loading"), t("taxes.mode_error"), move |market: Market| page.mode(market))}
            </Card>
            <Card title=t("taxes.rates")>
                {page.rates.view_as(Some(5), t("taxes.rates_loading"), t("taxes.rates_error"), move |rates: Page<TaxRate>| {
                    if rates.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        return view! {
                            <EmptyState heading=t("taxes.rates_empty") body=t("taxes.rates_empty_body")>
                                {move || (writable && closed()).then(new_rate)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    let rows = rates.data;
                    view! {
                        <p class="eu-label">{items(rows.len())}</p>
                        {move || page.categories.state.with(|s| {
                            let known = match s {
                                Some(Ok(known)) => known.as_slice(),
                                _ => &[],
                            };
                            rate_rows(rows.clone(), known, &href)
                        })}
                        <Pager cursor=cursor next=rates.meta.next_cursor/>
                    }
                    .into_any()
                })}
            </Card>
            <Card title=t("taxes.categories")>
                {page.categories.view_as(Some(2), t("taxes.categories_loading"), t("taxes.categories_error"), move |rows: Vec<TaxCategory>| {
                    if rows.is_empty() {
                        return view! {
                            <EmptyState heading=t("taxes.categories_empty") body=t("taxes.categories_empty_body")>
                                {move || (writable && closed()).then(new_category)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(rows.len())}</p>
                        {category_rows(rows, &href)}
                    }
                    .into_any()
                })}
            </Card>
        </div>
    }
}
