//! Stock level screens.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, Page, encode, page_path};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, Choices, Copyable, EmptyState, Fields, Header, LinkButton, Load, Pager, Select,
    date, error_for, field_errors, spawn_write,
};

pub const SEARCH: &str = "filter[search][contains]";
const LOCATION: &str = "filter[stock_location_id][eq]";
const LEVEL: &str = "filter[stock_level_id][eq]";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Location {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Level {
    pub id: String,
    pub stock_location_id: String,
    pub stock_location_name: String,
    pub variant_id: String,
    pub variant_name: String,
    pub variant_sku: Option<String>,
    #[serde(default)]
    pub options_text: String,
    pub count_on_hand: i32,
    pub allocated_count: i32,
    pub reserved_count: i32,
    pub available_count: i32,
    pub incoming_count: i32,
}

impl Level {
    fn counters(&self) -> [(&'static str, i32); 5] {
        [
            (t("stock.on_hand"), self.count_on_hand),
            (t("stock.allocated"), self.allocated_count),
            (t("stock.reserved"), self.reserved_count),
            (t("stock.available"), self.available_count),
            (t("stock.incoming"), self.incoming_count),
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.counters().iter().all(|(_, count)| *count == 0)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct VariantPick {
    pub id: String,
    pub product_name: String,
    pub sku: Option<String>,
    #[serde(default)]
    pub options_text: String,
}

impl VariantPick {
    pub fn label(&self) -> String {
        variant_label(&self.product_name, &self.options_text)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Movement {
    pub kind: String,
    pub quantity: i32,
    pub reason: Option<String>,
    pub order_id: Option<String>,
    pub order_number: Option<String>,
    pub stock_transfer_id: Option<String>,
    pub created_at: String,
}

impl Movement {
    pub fn label(&self) -> String {
        match self.kind.as_str() {
            "adjusted" => t("movement.adjusted"),
            "received" => t("movement.received"),
            "shipped" => t("movement.shipped"),
            "allocated" => t("movement.allocated"),
            "released" => t("movement.released"),
            "reserved" => t("movement.reserved"),
            "unreserved" => t("movement.unreserved"),
            other => return other.into(),
        }
        .into()
    }

    /// The change to the counter this movement describes.
    pub fn signed(&self) -> String {
        let quantity = i64::from(self.quantity);
        let change = match self.kind.as_str() {
            "shipped" | "released" | "unreserved" => -quantity,
            _ => quantity,
        };
        if change < 0 {
            format!("−{}", -change)
        } else {
            format!("+{change}")
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Reservation {
    pub quantity: i32,
    pub cart_id: Option<String>,
    pub order_id: Option<String>,
    pub expires_at: String,
    pub active: bool,
}

pub fn variant_label(name: &str, options: &str) -> String {
    if options.is_empty() {
        name.into()
    } else {
        format!("{name} ({options})")
    }
}

/// A whole number typed into a quantity field.
pub fn whole(value: &str) -> Option<i32> {
    let value = value.trim();
    let digits = value.strip_prefix('-').unwrap_or(value);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

pub fn levels_path(search: &str, location: &str, cursor: Option<&str>) -> String {
    page_path(
        "/stock_levels",
        &[(SEARCH, search), (LOCATION, location)],
        cursor,
    )
}

/// Every stock location of the store.
pub async fn locations(api: &StoreClient) -> Result<Vec<Location>, ClientError> {
    let mut all = Vec::new();
    let mut cursor = String::new();
    loop {
        let page: Page<Location> = api
            .get(&format!("/stock_locations?limit=100{cursor}"))
            .await?;
        all.extend(page.data);
        match page.meta.next_cursor {
            Some(next) => cursor = format!("&cursor={}", encode(&next)),
            None => return Ok(all),
        }
    }
}

pub fn location_options(rows: &[Location], active_only: bool) -> Vec<(String, String)> {
    rows.iter()
        .filter(|l| l.active || !active_only)
        .map(|l| (l.id.clone(), l.name.clone()))
        .collect()
}

/// Variants matching `term`, or none without calling the API when the caller cannot
/// read products or the term is shorter than two characters.
pub async fn variants(
    api: &StoreClient,
    permissions: &Permissions,
    term: &str,
    cursor: Option<&str>,
) -> Result<Page<VariantPick>, ClientError> {
    let term = term.trim();
    if !permissions.can("read_products") || term.chars().count() < 2 {
        return Ok(Page {
            data: Vec::new(),
            meta: Default::default(),
        });
    }
    api.get(&page_path("/variants", &[(SEARCH, term)], cursor))
        .await
}

/// The level already tracking `variant` at `location`.
pub async fn existing_level(
    api: &StoreClient,
    variant: &VariantPick,
    location: &str,
) -> Result<Option<Level>, ClientError> {
    // The list cannot filter by variant, so narrow it by the product name.
    let name: String = variant.product_name.chars().take(256).collect();
    let mut cursor: Option<String> = None;
    loop {
        let page: Page<Level> = api
            .get(&levels_path(&name, location, cursor.as_deref()))
            .await?;
        if let Some(found) = page.data.into_iter().find(|l| l.variant_id == variant.id) {
            return Ok(Some(found));
        }
        match page.meta.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok(None),
        }
    }
}

/// The message for a failed stock write.
pub fn stock_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = match err.code() {
        "negative_stock" => Some(t("error.negative_stock")),
        "same_location" => Some(t("error.same_location")),
        "insufficient_stock" => Some(t("error.insufficient_stock")),
        "items_required" => Some(t("error.items_required")),
        "not_editable" | "invalid_transition" => Some(t("error.not_editable")),
        "incoming_stock" => Some(t("error.incoming_stock")),
        "quantity_overflow" => Some(t("error.quantity_overflow")),
        "location_deleted" => Some(t("error.location_deleted")),
        _ => None,
    };
    if let Some(known) = known {
        return known.into();
    }
    if err.status() == Some(401) {
        return t("error.session").into();
    }
    let fields = field_errors(err);
    if fields.is_empty() && err.status().is_some_and(|status| status < 500) {
        return crate::ui::write_error(err, banner, shown);
    }
    fields
        .iter()
        .filter(|(field, _)| !shown.contains(&field.as_str()))
        .fold(banner.to_owned(), |out, (field, message)| {
            format!("{out} {field}: {message}.")
        })
}

pub fn saved(record: &str) -> String {
    t("common.saved").replace("{Record}", record)
}

pub fn invalid(
    errors: RwSignal<Fields>,
    banner: RwSignal<Option<String>>,
    found: Fields,
    message: &str,
) -> bool {
    if found.is_empty() {
        return false;
    }
    errors.try_set(found);
    banner.try_set(Some(message.into()));
    true
}

pub fn fail(
    err: &ClientError,
    errors: RwSignal<Fields>,
    banner: RwSignal<Option<String>>,
    message: &str,
    shown: &[&str],
) {
    errors.try_set(field_errors(err));
    banner.try_set(Some(stock_error(err, message, shown)));
}

/// Whether the header shows the create action of a paged list.
pub fn list_action<T: Send + Sync + 'static>(
    list: Load<Page<T>>,
    allowed: bool,
    filtered: Signal<bool>,
) -> Signal<bool> {
    Signal::derive(move || {
        allowed
            && (filtered.get()
                || list
                    .state
                    .with(|s| !matches!(s, Some(Ok(page)) if page.data.is_empty())))
    })
}

/// The variant's name, options and SKU in a table cell.
pub fn variant_cell(name: AnyView, options: String, sku: Option<String>) -> impl IntoView + use<> {
    view! {
        <div class="line">
            {name}
            {(!options.is_empty()).then(|| view! { <span class="eu-label">{options}</span> })}
            <span class="eu-label">{sku.unwrap_or_else(|| t("options.none").into())}</span>
        </div>
    }
}

/// Moves focus to the element `id` once the current update has rendered.
pub fn focus_later(id: String) {
    #[cfg(target_arch = "wasm32")]
    request_animation_frame(move || {
        use leptos::wasm_bindgen::JsCast;
        if let Some(target) = document()
            .get_element_by_id(&id)
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let _ = target.focus();
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    let _ = id;
}

/// Searches variants as the user types.
#[component]
pub fn VariantPicker(
    id: &'static str,
    api: StoreClient,
    permissions: std::sync::Arc<Permissions>,
    on_pick: Callback<VariantPick>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
) -> impl IntoView {
    let input = RwSignal::new(String::new());
    let term = Memo::new(move |_| {
        input.with(|v| {
            let v = v.trim();
            (v.chars().count() >= 2).then(|| v.to_owned())
        })
    });
    let cursor = RwSignal::new(None::<String>);
    let restart = move || {
        if cursor.try_with_untracked(Option::is_some) == Some(true) {
            cursor.set(None);
        }
    };
    let found = load_with(api, move |api| {
        let term = term.get().unwrap_or_default();
        let at = cursor.get();
        let permissions = permissions.clone();
        async move { variants(&api, &permissions, &term, at.as_deref()).await }
    });
    view! {
        <div
            class="stack tight"
            on:input=move |_| restart()
            on:keydown=move |event| {
                if event.key() == "Enter" && event_target::<web_sys::Element>(&event).id() == id {
                    event.prevent_default();
                }
            }
        >
            <TextField id=id label=t("picker.label") value=input kind="search" autocomplete="off" disabled=disabled error=error/>
            {move || {
                if term.with(Option::is_none) {
                    return view! { <p class="eu-label">{t("picker.help")}</p> }.into_any();
                }
                found
                    .view_as(Some(1), t("picker.loading"), t("picker.error"), move |page: Page<VariantPick>| {
                        let rows = page.data;
                        if rows.is_empty() && cursor.with_untracked(Option::is_none) {
                            return view! { <p class="eu-label" role="status">{t("picker.none")}</p> }.into_any();
                        }
                        view! {
                            <ul class="picks" aria-label=t("picker.results")>
                                {rows
                                    .into_iter()
                                    .map(|row| {
                                        let label = row.label();
                                        let sku = row.sku.clone().unwrap_or_else(|| t("options.none").into());
                                        let row = StoredValue::new(row);
                                        view! {
                                            <li>
                                                <button
                                                    type="button"
                                                    class="pick"
                                                    disabled=move || disabled.get()
                                                    on:click=move |_| {
                                                        on_pick.run(row.get_value());
                                                        restart();
                                                        input.try_set(String::new());
                                                    }
                                                >
                                                    <span>{label}</span>
                                                    " "
                                                    <span class="eu-label">{sku}</span>
                                                </button>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                            <Pager cursor=cursor next=page.meta.next_cursor/>
                        }
                        .into_any()
                    })
                    .into_any()
            }}
        </div>
    }
}

#[derive(Clone, Copy, Default)]
pub struct AddLevelForm {
    pub variant: RwSignal<Option<VariantPick>>,
    pub location: RwSignal<String>,
    pub count: RwSignal<String>,
    pub existing: RwSignal<Option<String>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl AddLevelForm {
    pub async fn submit(self, api: &StoreClient) -> bool {
        self.errors.set(Fields::new());
        self.error.set(None);
        self.existing.set(None);
        let variant = self.variant.get_untracked();
        let location = self.location.get_untracked();
        let count = whole(&self.count.get_untracked()).filter(|n| *n >= 0);
        let mut found = Fields::new();
        if variant.is_none() {
            found.insert("variant_id".into(), t("picker.required").into());
        }
        if location.is_empty() {
            found.insert(
                "stock_location_id".into(),
                t("stock.location_required").into(),
            );
        }
        if count.is_none() {
            found.insert("count_on_hand".into(), t("product.stock_invalid").into());
        }
        let message = t("stock.add_error");
        if invalid(self.errors, self.error, found, message) {
            return false;
        }
        let (Some(variant), Some(count)) = (variant, count) else {
            return false;
        };
        let result = async {
            if let Some(level) = existing_level(api, &variant, &location).await? {
                return Ok(Some(level.id));
            }
            let body = json!({ "stock_levels": [{
                "variant_id": variant.id,
                "stock_location_id": location,
                "count_on_hand": count,
            }] });
            Call::new("POST", "/stock_levels/bulk_upsert", Some(body))
                .send::<Value>(api)
                .await?;
            Ok(None)
        }
        .await;
        match result {
            Ok(None) => {
                self.variant.try_set(None);
                self.count.try_set(String::new());
                true
            }
            Ok(Some(id)) => {
                self.existing.try_set(Some(id));
                self.errors.try_set(Fields::from([(
                    "variant_id".into(),
                    t("stock.exists").into(),
                )]));
                false
            }
            Err(err) => {
                fail(
                    &err,
                    self.errors,
                    self.error,
                    message,
                    &["variant_id", "stock_location_id", "count_on_hand"],
                );
                false
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct ChangeForm {
    pub mode: RwSignal<&'static str>,
    pub amount: RwSignal<String>,
    pub reason: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl Default for ChangeForm {
    fn default() -> Self {
        Self {
            mode: RwSignal::new("adjust"),
            amount: RwSignal::new(String::new()),
            reason: RwSignal::new(String::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }
}

/// The on-hand count a stock change would leave.
pub fn preview(mode: &str, amount: &str, current: i32) -> Option<i64> {
    let amount = i64::from(whole(amount)?);
    match mode {
        "recount" => (amount >= 0).then_some(amount),
        _ => (amount != 0).then_some(i64::from(current) + amount),
    }
}

impl ChangeForm {
    pub fn call(self, id: &str) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let amount = whole(&self.amount.get_untracked());
        let mut found = Fields::new();
        let body = if self.mode.get_untracked() == "recount" {
            let count = amount.filter(|n| *n >= 0);
            if count.is_none() {
                found.insert("count_on_hand".into(), t("product.stock_invalid").into());
            }
            json!({ "count_on_hand": count, "reason": "recount" })
        } else {
            let change = amount.filter(|n| *n != 0);
            if change.is_none() {
                found.insert("adjustment".into(), t("stock.adjustment_invalid").into());
            }
            let reason = self.reason.get_untracked().trim().to_owned();
            if reason.is_empty() {
                found.insert("reason".into(), t("stock.reason_required").into());
            }
            json!({ "adjustment": change, "reason": reason })
        };
        if invalid(self.errors, self.error, found, t("stock.change_error")) {
            return None;
        }
        Some(Call::new(
            "PATCH",
            format!("/stock_levels/{id}"),
            Some(body),
        ))
    }

    pub async fn submit(self, api: &StoreClient, id: &str) -> Option<Level> {
        let call = self.call(id)?;
        match call.send::<Level>(api).await {
            Ok(level) => {
                self.amount.try_set(String::new());
                self.reason.try_set(String::new());
                Some(level)
            }
            Err(err) => {
                fail(
                    &err,
                    self.errors,
                    self.error,
                    t("stock.change_error"),
                    &["adjustment", "count_on_hand", "reason"],
                );
                if err.code() == "negative_stock" {
                    let field = if self.mode.try_get_untracked() == Some("recount") {
                        "count_on_hand"
                    } else {
                        "adjustment"
                    };
                    self.errors.try_set(Fields::from([(
                        field.into(),
                        t("error.negative_stock").into(),
                    )]));
                    self.error.try_set(Some(t("stock.change_error").into()));
                }
                None
            }
        }
    }
}

pub fn level_rows(rows: Vec<Level>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let mut columns = vec![t("stock.product"), t("stock.location")];
    if let Some(first) = rows.first() {
        columns.extend(first.counters().map(|(label, _)| label));
    }
    let body = rows
        .into_iter()
        .map(|level| {
            let link = href(&format!("inventory?level={}", encode(&level.id)));
            let counts = level
                .counters()
                .map(|(_, n)| view! { <td class="num">{n}</td> })
                .collect_view();
            view! {
                <tr>
                    <td class="wrap">
                        {variant_cell(
                            view! { <a href=link>{level.variant_name}</a> }.into_any(),
                            level.options_text,
                            level.variant_sku,
                        )}
                    </td>
                    <td><span class="clamp">{level.stock_location_name}</span></td>
                    {counts}
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=columns>{body}</Table> }
}

pub fn inventory_page(ctx: RouteCtx) -> impl IntoView {
    let query = use_query_map();
    let level = Memo::new(move |_| query.with(|q| q.get("level").filter(|id| !id.is_empty())));
    let notice = RwSignal::new(None::<String>);
    move || match level.get() {
        Some(id) => level_page(ctx.clone(), id, notice).into_any(),
        None => levels_page(ctx.clone(), notice).into_any(),
    }
}

fn levels_page(ctx: RouteCtx, notice: RwSignal<Option<String>>) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_stock");
    let picks = tenant.permissions.can("read_products");
    let adds = writable && picks;
    let query = use_query_map();
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let location = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let filtered = Signal::derive(move || {
        !search.with(String::is_empty)
            || !location.with(String::is_empty)
            || cursor.with(Option::is_some)
    });
    let places = load_with(
        tenant.api.clone(),
        |api| async move { locations(&api).await },
    );
    let list = load_with(tenant.api.clone(), move |api| {
        let path = levels_path(&search.get(), &location.get(), cursor.get().as_deref());
        async move { api.get::<Page<Level>>(&path).await }
    });
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let create = move || view! { <LinkButton href=href("inventory?new") label=t("stock.add")/> };
    let shown = list_action(list, adds, filtered);
    let nav = StoredValue::new(ctx);
    let close = move || nav.with_value(|ctx| ctx.navigate(href("inventory")));
    let api = StoredValue::new(tenant.api.clone());
    let permissions = StoredValue::new(tenant.permissions.clone());
    let busy = RwSignal::new(false);

    let form_view = move || {
        if !creating.get() {
            return None;
        }
        if !picks {
            return Some(
                view! {
                    <Card title=t("stock.add")>
                        <p class="muted">{t("picker.unavailable")}</p>
                        <div class="actions">
                            <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| close())>
                                {t("common.close_form")}
                            </Button>
                        </div>
                    </Card>
                }
                .into_any(),
            );
        }
        let form = AddLevelForm::default();
        Some(
            view! {
                <form
                    class="eu-card"
                    aria-label=t("stock.add")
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
                            let done = form.submit(&api).await;
                            busy.try_set(false);
                            if done {
                                notice.try_set(Some(saved(t("stock.record"))));
                                list.reload();
                                if creating.try_get_untracked() == Some(true) {
                                    close();
                                }
                            }
                        });
                    }
                >
                    <h2>{t("stock.add")}</h2>
                    {places.view_as(None, t("stock.add_loading"), t("locations.error"), move |rows: Vec<Location>| {
                        if form.location.with_untracked(String::is_empty)
                            && let Some(home) = rows.iter().find(|l| l.is_default)
                        {
                            form.location.set(home.id.clone());
                        }
                        let options = location_options(&rows, false);
                        let variant_error = error_for(form.errors, "variant_id");
                        view! {
                            <Banner message=form.error/>
                            <Show when=move || form.variant.with(Option::is_none) && form.count.with(String::is_empty)>
                                <p class="eu-label">{t("stock.add_help")}</p>
                            </Show>
                            {move || match form.variant.get() {
                                Some(pick) => view! {
                                    <div class="eu-field">
                                        <span class="eu-label">{t("product.variant")}</span>
                                        <div class="spread">
                                            <div class="line">
                                                <strong>{pick.label()}</strong>
                                                <span class="eu-label">{pick.sku.clone().unwrap_or_else(|| t("options.none").into())}</span>
                                            </div>
                                            <Button
                                                variant=ButtonVariant::Outline
                                                disabled=busy
                                                on_click=Callback::new(move |_| {
                                                    form.variant.set(None);
                                                    focus_later("level-variant".into());
                                                    form.existing.set(None);
                                                    form.errors.update(|e| { e.remove("variant_id"); });
                                                })
                                            >
                                                {t("picker.change")}
                                            </Button>
                                        </div>
                                        {move || variant_error.get().map(|e| view! { <p class="eu-field-error" role="alert">{e}</p> })}
                                        {move || form.existing.get().map(|id| view! {
                                            <a href=href(&format!("inventory?level={}", encode(&id)))>{t("stock.open")}</a>
                                        })}
                                    </div>
                                }
                                .into_any(),
                                None => view! {
                                    <VariantPicker
                                        id="level-variant"
                                        api=api.get_value()
                                        permissions=permissions.get_value()
                                        disabled=busy
                                        error=variant_error
                                        on_pick=Callback::new(move |pick| {
                                            form.errors.update(|e| { e.remove("variant_id"); });
                                            form.variant.set(Some(pick));
                                            focus_later("level-count".into());
                                        })
                                    />
                                }
                                .into_any(),
                            }}
                            <div class="pair">
                                <Select
                                    id="level-location"
                                    label=t("stock.location")
                                    value=form.location
                                    options=options
                                    blank=t("stock.choose_location")
                                    disabled=busy
                                    error=error_for(form.errors, "stock_location_id")
                                    on_change=Callback::new(move |()| {
                                        form.existing.set(None);
                                        form.errors.update(|e| { e.remove("variant_id"); });
                                    })
                                />
                                <TextField
                                    id="level-count"
                                    label=t("product.stock")
                                    value=form.count
                                    kind="number"
                                    disabled=busy
                                    error=error_for(form.errors, "count_on_hand")
                                />
                            </div>
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| close())>
                                    {t("common.close_form")}
                                </Button>
                                <Button submit=true loading=busy>
                                    {move || if busy.get() { t("stock.adding") } else { t("stock.add") }}
                                </Button>
                            </div>
                        }
                    })}
                    <Show when=move || !places.state.with(|s| matches!(s, Some(Ok(_))))>
                        <div class="actions">
                            <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| close())>
                                {t("common.close_form")}
                            </Button>
                        </div>
                    </Show>
                </form>
            }
            .into_any(),
        )
    };

    let options = Signal::derive(move || {
        places.state.with(|s| match s {
            Some(Ok(rows)) => location_options(rows, false),
            _ => Vec::new(),
        })
    });
    view! {
        <div class="stack page">
            <Header title=t("inventory.title")>{move || (shown.get() && !creating.get()).then(create)}</Header>
            <Banner message=notice tone="success"/>
            {form_view}
            <form
                class="search filters"
                role="search"
                on:submit=move |event| {
                    event.prevent_default();
                    let term = input.get_untracked().trim().to_owned();
                    if term == search.get_untracked() && cursor.with_untracked(Option::is_none) {
                        list.reload();
                    } else {
                        cursor.set(None);
                        search.set(term);
                    }
                }
            >
                <TextField id="search" label=t("stock.search") value=input kind="search"/>
                <Select
                    id="location-filter"
                    label=t("stock.location")
                    value=location
                    options=options
                    blank=t("stock.all_locations")
                    on_change=Callback::new(move |()| cursor.set(None))
                />
                <Button variant=ButtonVariant::Outline submit=true>{t("stock.search_submit")}</Button>
            </form>
            {move || {
                (!creating.get() && places.state.with(|s| matches!(s, Some(Err(_)))))
                    .then(|| view! {
                        <ecom_ui::ErrorState message=t("locations.error") on_retry=Callback::new(move |()| places.reload())/>
                    })
            }}
            {list.view_as(Some(7), t("stock.loading"), t("stock.error"), move |page: Page<Level>| {
                if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                    if filtered.get_untracked() {
                        return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                    }
                    return view! {
                        <EmptyState heading=t("stock.empty") body=t("stock.empty_body")>
                            {move || (adds && !creating.get()).then(create)}
                        </EmptyState>
                    }
                    .into_any();
                }
                view! {
                    <p class="eu-label">{items(page.data.len())}</p>
                    {level_rows(page.data, &href)}
                    <Pager cursor=cursor next=page.meta.next_cursor/>
                }
                .into_any()
            })}
        </div>
    }
}

fn order_link(store: &str, id: &str, label: String, readable: bool) -> AnyView {
    if readable {
        let href = store_href(store, &format!("orders/{}", encode(id)));
        view! { <a href=href>{label}</a> }.into_any()
    } else {
        label.into_any()
    }
}

pub fn movement_rows(
    rows: Vec<Movement>,
    store: &str,
    timezone: &str,
    orders: bool,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|m| {
            let cause = match (&m.order_id, &m.stock_transfer_id) {
                (Some(id), _) => {
                    let label = m.order_number.clone().unwrap_or_else(|| t("order.heading").into());
                    order_link(store, id, label, orders)
                }
                (None, Some(id)) => view! {
                    <a href=store_href(store, &format!("transfers/{}", encode(id)))>{t("transfer.heading")}</a>
                }
                .into_any(),
                _ => view! { <span class="muted">{t("options.none")}</span> }.into_any(),
            };
            view! {
                <tr>
                    <td><span class="eu-label">{date(&m.created_at, timezone)}</span></td>
                    <td>{m.label()}</td>
                    <td class="num">{m.signed()}</td>
                    <td><span class="clamp">{m.reason.clone().unwrap_or_else(|| t("options.none").into())}</span></td>
                    <td>{cause}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("movement.time"), t("movement.kind"), t("order.quantity"), t("stock.reason"), t("movement.cause")]>
            {body}
        </Table>
    }
}

pub fn reservation_rows(
    rows: Vec<Reservation>,
    store: &str,
    timezone: &str,
    orders: bool,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|r| {
            let (owner, expiry) = match (&r.order_id, &r.cart_id) {
                // Order allocations carry an expiry the kernel ignores.
                (Some(id), _) => (
                    order_link(store, id, t("order.heading").into(), orders),
                    t("options.none").to_owned(),
                ),
                (None, cart) => (
                    view! {
                        <span class="actions start holder">
                            {t("reservation.cart")}
                            {cart.clone().map(|id| view! { <Copyable value=id label=t("reservation.copy_cart")/> })}
                        </span>
                    }
                    .into_any(),
                    date(&r.expires_at, timezone),
                ),
            };
            view! {
                <tr>
                    <td class="num">{r.quantity}</td>
                    <td>{owner}</td>
                    <td><span class="eu-label">{expiry}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("order.quantity"), t("reservation.owner"), t("reservation.expires")]>{body}</Table>
    }
}

fn level_page(ctx: RouteCtx, id: String, notice: RwSignal<Option<String>>) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_stock");
    let orders = tenant.permissions.can("read_orders");
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let id = StoredValue::new(id);
    let detail = load_with(tenant.api.clone(), move |api| {
        let id = id.with_value(|id| encode(id));
        async move {
            let level = api.get::<Level>(&format!("/stock_levels/{id}")).await?;
            Ok((api::context(&api).await?.timezone, level))
        }
    });
    let held_cursor = RwSignal::new(None::<String>);
    let held = load_with(tenant.api.clone(), move |api| {
        let path = page_path(
            "/stock_reservations",
            &[(LEVEL, &id.get_value())],
            held_cursor.get().as_deref(),
        );
        async move { api.get::<Page<Reservation>>(&path).await }
    });
    let moved_cursor = RwSignal::new(None::<String>);
    let moved = load_with(tenant.api.clone(), move |api| {
        let path = page_path(
            "/stock_movements",
            &[(LEVEL, &id.get_value())],
            moved_cursor.get().as_deref(),
        );
        async move { api.get::<Page<Movement>>(&path).await }
    });
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let form = ChangeForm::default();
    let open = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let done = RwSignal::new(None::<String>);
    notice.set(None);

    let remove = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        let (api, id) = (api.get_value(), id.with_value(|id| encode(id)));
        spawn_write(async move {
            let result = Call::new("DELETE", format!("/stock_levels/{id}"), None)
                .send::<Value>(&api)
                .await;
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            match result {
                Ok(_) => {
                    notice.set(Some(t("stock.removed").into()));
                    nav.with_value(|ctx| ctx.navigate(href("inventory")));
                }
                Err(err) => error.set(Some(stock_error(&err, t("stock.remove_error"), &[]))),
            }
        });
    });

    let save = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        done.set(None);
        error.set(None);
        let (api, id) = (api.get_value(), id.with_value(|id| encode(id)));
        spawn_write(async move {
            let level = form.submit(&api, &id).await;
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            if let Some(level) = level {
                open.set(false);
                done.set(Some(saved(t("stock.record"))));
                detail.state.update(|s| {
                    if let Some(Ok((_, current))) = s {
                        *current = level;
                    }
                });
                held.reload();
                moved.restart(moved_cursor);
            }
        });
    };

    let amount_error = Signal::derive(move || {
        form.errors.with(|e| {
            e.get("adjustment")
                .or_else(|| e.get("count_on_hand"))
                .cloned()
        })
    });
    let recount = Signal::derive(move || form.mode.get() == "recount");

    view! {
        <div class="stack page">
            <a href=href("inventory") class="back">{t("stock.back")}</a>
            <Banner message=error/>
            <Banner message=done tone="success"/>
            {detail.record_as(t("stock.detail_loading"), t("stock.detail_error"), move |(timezone, level): (String, Level)| {
                let current = level.count_on_hand;
                let counters = level.counters().into_iter().map(|(label, n)| view! {
                    <div><dt class="eu-label">{label}</dt><dd class="num">{n}</dd></div>
                }).collect_view();
                let zone = timezone.clone();
                view! {
                    <header class="page-header top">
                        <div class="stack tight">
                            <h1>{level.variant_name.clone()}</h1>
                            {(!level.options_text.is_empty()).then(|| view! { <p class="eu-label">{level.options_text.clone()}</p> })}
                            {match level.variant_sku.clone() {
                                Some(sku) => view! { <Copyable value=sku label=t("product.copy_sku")/> }.into_any(),
                                None => view! { <p class="eu-label">{t("product.sku")} ": " {t("options.none")}</p> }.into_any(),
                            }}
                            <p class="breakable">{level.stock_location_name.clone()}</p>
                        </div>
                        <div class="actions">
                            {move || (writable && !open.get()).then(|| view! {
                                <Button disabled=busy on_click=Callback::new(move |_| {
                                    form.errors.set(Fields::new());
                                    form.error.set(None);
                                    open.set(true);
                                })>
                                    {t("stock.adjust")}
                                </Button>
                            })}
                        </div>
                    </header>
                    {level.is_empty().then(|| view! {
                        <div class="notice"><EmptyState heading=t("stock.detail_empty") body=t("stock.detail_empty_body")/></div>
                    })}
                    <div class=if writable { "editor" } else { "stack" }>
                        <div class="stack">
                            <Card title=t("stock.counters")>
                                <dl class="counters">{counters}</dl>
                            </Card>
                            <Show when=move || writable && open.get()>
                                <form class="eu-card" aria-label=t("stock.change") novalidate on:submit=save>
                                    <h2>{t("stock.change")}</h2>
                                    <Banner message=form.error/>
                                    <Show when=move || form.amount.with(String::is_empty)>
                                        <p class="eu-label">{t("stock.change_help")}</p>
                                    </Show>
                                    <Choices
                                        name="stock-mode"
                                        legend=t("stock.mode")
                                        value=form.mode
                                        choices=vec![("adjust", t("stock.mode_adjust")), ("recount", t("stock.mode_recount"))]
                                        disabled=busy
                                    />
                                    <TextField
                                        id="stock-amount"
                                        label=Signal::derive(move || if recount.get() { t("stock.counted") } else { t("stock.adjustment") }.to_owned())
                                        value=form.amount
                                        kind="number"
                                        disabled=busy
                                        error=amount_error
                                    />
                                    <Show when=move || !recount.get()>
                                        <TextField
                                            id="stock-reason"
                                            label=t("stock.reason")
                                            value=form.reason
                                            disabled=busy
                                            error=error_for(form.errors, "reason")
                                        />
                                    </Show>
                                    <p class="eu-label num" aria-live="polite">
                                        {move || {
                                            let next = form.amount.with(|a| preview(form.mode.get(), a, current));
                                            next.map(|n| t("stock.preview").replace("{from}", &current.to_string()).replace("{to}", &n.to_string()))
                                        }}
                                    </p>
                                    <div class="actions">
                                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| open.set(false))>
                                            {t("common.close_form")}
                                        </Button>
                                        <Button submit=true loading=busy>
                                            {move || if busy.get() {
                                                t("stock.saving")
                                            } else if recount.get() {
                                                t("stock.mode_recount")
                                            } else {
                                                t("stock.adjust")
                                            }}
                                        </Button>
                                    </div>
                                </form>
                            </Show>
                            <Card title=t("reservation.title")>
                                {held.view_as(Some(3), t("reservation.loading"), t("reservation.error"), move |page: Page<Reservation>| {
                                    let rows: Vec<_> = page.data.into_iter().filter(|r| r.active).collect();
                                    let body = if rows.is_empty() {
                                        view! { <EmptyState heading=t("reservation.empty") body=t("reservation.empty_body")/> }.into_any()
                                    } else {
                                        view! {
                                            <p class="eu-label">{items(rows.len())}</p>
                                            {store.with_value(|s| reservation_rows(rows, s, &zone, orders))}
                                        }
                                        .into_any()
                                    };
                                    view! { {body} <Pager cursor=held_cursor next=page.meta.next_cursor/> }
                                })}
                            </Card>
                        </div>
                        {writable.then(|| view! {
                            <div class="stack">
                                <Card title=t("stock.actions")>
                                    <div class="actions start">
                                        <LinkButton
                                            href=href(&format!(
                                                "transfers?new&variant_id={}&stock_location_id={}",
                                                encode(&level.variant_id),
                                                encode(&level.stock_location_id),
                                            ))
                                            label=t("transfer.create")
                                            outline=true
                                        />
                                    </div>
                                    <div class="divider">
                                        <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| confirm.set(true))>
                                            {t("stock.remove")}
                                        </Button>
                                    </div>
                                </Card>
                            </div>
                        })}
                    </div>
                    <Card title=t("movement.title")>
                        {moved.view_as(Some(5), t("movement.loading"), t("movement.error"), move |page: Page<Movement>| {
                            let body = if page.data.is_empty() {
                                view! { <EmptyState heading=t("movement.empty") body=t("movement.empty_body")/> }.into_any()
                            } else {
                                view! {
                                    <p class="eu-label">{items(page.data.len())}</p>
                                    {store.with_value(|s| movement_rows(page.data, s, &timezone, orders))}
                                }
                                .into_any()
                            };
                            view! { {body} <Pager cursor=moved_cursor next=page.meta.next_cursor/> }
                        })}
                    </Card>
                }
            })}
            <ConfirmDialog
                open=confirm
                title=t("stock.remove")
                message=t("stock.remove_confirm")
                confirm_label=t("stock.remove")
                dismiss_label=t("stock.keep")
                destructive=true
                on_confirm=remove
            />
        </div>
    }
}
