//! Stock transfer screens.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::NavigateOptions;
use leptos_router::hooks::{use_location, use_navigate, use_query_map};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, Page, encode, optional, page_path};
use crate::inventory::{
    Location, SEARCH, VariantPick, VariantPicker, fail, focus_later, invalid, list_action,
    location_options, locations, saved, stock_error, variant_cell, variant_label, whole,
};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, Choices, CopyButton, EmptyState, Fields, Header, LinkButton, Load, Pager,
    Rows, Select, date, error_for, spawn_write,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Transfer {
    pub id: String,
    pub number: String,
    pub status: String,
    pub source_location_name: String,
    pub destination_location_name: String,
    pub reference: Option<String>,
    pub notes: Option<String>,
    pub shipped_at: Option<String>,
    pub received_at: Option<String>,
    pub close_reason: Option<String>,
    pub quantity_shipped: i64,
    pub quantity_received: i64,
    pub editable: bool,
    pub created_at: String,
    #[serde(default)]
    pub items: Vec<TransferItem>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TransferItem {
    pub id: String,
    pub variant_id: String,
    pub variant_name: String,
    pub variant_sku: Option<String>,
    #[serde(default)]
    pub options_text: String,
    pub quantity_shipped: i32,
    pub quantity_received: i32,
    pub outstanding: i32,
}

impl TransferItem {
    fn label(&self) -> String {
        variant_label(&self.variant_name, &self.options_text)
    }
}

#[derive(Debug, Deserialize)]
struct Receipt {
    stock_transfer: Transfer,
}

impl Transfer {
    pub fn in_flight(&self) -> bool {
        matches!(self.status.as_str(), "in_transit" | "partially_received")
    }

    pub fn can_edit(&self, permissions: &Permissions) -> bool {
        self.editable && permissions.can("write_stock")
    }

    pub fn can_receive(&self, permissions: &Permissions) -> bool {
        self.in_flight() && permissions.can("write_stock")
    }
}

fn path(id: &str, action: &str) -> String {
    format!("/stock_transfers/{}{action}", encode(id))
}

pub fn transfers_path(search: &str, cursor: Option<&str>) -> String {
    page_path("/stock_transfers", &[(SEARCH, search)], cursor)
}

#[derive(Clone, Copy, Default)]
pub struct CreateForm {
    pub source: RwSignal<String>,
    pub destination: RwSignal<String>,
    pub variant: StoredValue<Option<String>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl CreateForm {
    pub async fn submit(self, api: &StoreClient) -> Option<Transfer> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let source = self.source.get_untracked();
        let destination = self.destination.get_untracked();
        let mut found = Fields::new();
        for (field, value) in [
            ("source_location_id", &source),
            ("destination_location_id", &destination),
        ] {
            if value.is_empty() {
                found.insert(field.into(), t("stock.location_required").into());
            }
        }
        if !source.is_empty() && source == destination {
            found.insert(
                "destination_location_id".into(),
                t("error.same_location").into(),
            );
        }
        let message = t("transfer.create_error");
        if invalid(self.errors, self.error, found, message) {
            return None;
        }
        let mut body =
            json!({ "source_location_id": source, "destination_location_id": destination });
        if let Some(variant) = self.variant.get_value() {
            body["items"] = json!([{ "variant_id": variant, "quantity_shipped": 1 }]);
        }
        match Call::new("POST", "/stock_transfers", Some(body))
            .send(api)
            .await
        {
            Ok(transfer) => Some(transfer),
            Err(err) => {
                fail(
                    &err,
                    self.errors,
                    self.error,
                    message,
                    &["source_location_id", "destination_location_id"],
                );
                None
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct ItemRow {
    pub variant: StoredValue<String>,
    pub name: StoredValue<(String, String, Option<String>)>,
    pub quantity: RwSignal<String>,
}

impl ItemRow {
    pub fn label(self) -> String {
        self.name
            .with_value(|(name, options, _)| variant_label(name, options))
    }
}

#[derive(Clone, Copy)]
pub struct ItemsForm {
    pub rows: RwSignal<Vec<ItemRow>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    baseline: StoredValue<Vec<(String, String)>>,
    owner: Rows,
}

impl ItemsForm {
    pub fn new(transfer: &Transfer) -> Self {
        let form = Self {
            rows: RwSignal::new(Vec::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            baseline: StoredValue::new(Vec::new()),
            owner: Rows::here(),
        };
        form.reset(transfer);
        form
    }

    fn row(
        self,
        variant: String,
        name: (String, String, Option<String>),
        quantity: i32,
    ) -> ItemRow {
        self.owner.make(|| ItemRow {
            variant: StoredValue::new(variant),
            name: StoredValue::new(name),
            quantity: RwSignal::new(quantity.to_string()),
        })
    }

    pub fn reset(self, transfer: &Transfer) {
        let rows: Vec<ItemRow> = transfer
            .items
            .iter()
            .map(|i| {
                self.row(
                    i.variant_id.clone(),
                    (
                        i.variant_name.clone(),
                        i.options_text.clone(),
                        i.variant_sku.clone(),
                    ),
                    i.quantity_shipped,
                )
            })
            .collect();
        self.baseline.set_value(
            transfer
                .items
                .iter()
                .map(|i| (i.variant_id.clone(), i.quantity_shipped.to_string()))
                .collect(),
        );
        self.rows.set(rows);
    }

    /// Adds a variant unless it is already on the transfer.
    pub fn add(self, pick: VariantPick) -> bool {
        if self
            .rows
            .with_untracked(|rows| rows.iter().any(|r| r.variant.with_value(|v| *v == pick.id)))
        {
            self.errors.update(|e| {
                e.insert("variant_id".into(), t("transfer.duplicate").into());
            });
            return false;
        }
        self.errors.update(|e| {
            e.remove("variant_id");
        });
        self.error.set(None);
        let row = self.row(pick.id, (pick.product_name, pick.options_text, pick.sku), 1);
        self.rows.update(|rows| rows.push(row));
        true
    }

    pub fn remove(self, variant: &str) {
        self.rows
            .update(|rows| rows.retain(|r| r.variant.with_value(|v| v != variant)));
    }

    fn snapshot(self) -> Vec<(String, String)> {
        self.rows.with_untracked(|rows| {
            rows.iter()
                .map(|r| {
                    (
                        r.variant.get_value(),
                        r.quantity.get_untracked().trim().to_owned(),
                    )
                })
                .collect()
        })
    }

    pub fn dirty(self) -> bool {
        let now = self.snapshot();
        self.baseline.with_value(|saved| *saved != now)
    }

    pub async fn save(self, api: &StoreClient, id: &str) -> Option<Transfer> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let sent = self.snapshot();
        let mut found = Fields::new();
        let mut lines = Vec::new();
        for (variant, quantity) in &sent {
            match whole(quantity).filter(|n| *n > 0) {
                Some(n) => lines.push(json!({ "variant_id": variant, "quantity_shipped": n })),
                None => {
                    found.insert(variant.clone(), t("transfer.quantity_invalid").into());
                }
            }
        }
        let message = t("transfer.items_error");
        if invalid(self.errors, self.error, found, message) {
            return None;
        }
        match Call::new("PATCH", path(id, ""), Some(json!({ "items": lines })))
            .send::<Transfer>(api)
            .await
        {
            Ok(transfer) => {
                self.baseline.try_update_value(|b| *b = sent);
                Some(transfer)
            }
            Err(err) => {
                fail(&err, self.errors, self.error, message, &[]);
                None
            }
        }
    }

    /// Saves unsaved items, then ships the transfer.
    pub async fn ship(self, api: &StoreClient, id: &str) -> Result<Transfer, ShipFailure> {
        if self.rows.with_untracked(Vec::is_empty) {
            self.error.set(Some(t("error.items_required").into()));
            return Err(ShipFailure::Items);
        }
        let mut saved = None;
        if self.dirty() {
            saved = Some(Box::new(
                self.save(api, id).await.ok_or(ShipFailure::Items)?,
            ));
        }
        Call::new("POST", path(id, "/mark_in_transit"), Some(json!({})))
            .send(api)
            .await
            .map_err(|error| ShipFailure::Refused { error, saved })
    }
}

#[derive(Debug, PartialEq)]
pub enum ShipFailure {
    /// The items form shows why.
    Items,
    /// Shipping failed, possibly after `saved` items were stored.
    Refused {
        error: ClientError,
        saved: Option<Box<Transfer>>,
    },
}

/// Whether a received quantity is above what the line still owes.
pub fn over_received(value: &str, outstanding: i32) -> bool {
    whole(value).is_some_and(|n| n > outstanding)
}

/// Reads a one-time flag from the address and removes it, so a reload does not repeat it.
pub fn take_flag(flag: &str) -> bool {
    let present = use_query_map().with_untracked(|q| q.get(flag).is_some());
    if present {
        let navigate = use_navigate();
        let location = use_location();
        let path = location.pathname.get_untracked();
        let search = location.search.get_untracked();
        leptos::task::spawn_local(async move {
            if location.pathname.try_get_untracked().as_ref() != Some(&path)
                || location.search.try_get_untracked().as_ref() != Some(&search)
            {
                return;
            }
            navigate(
                &path,
                NavigateOptions {
                    replace: true,
                    scroll: false,
                    ..Default::default()
                },
            );
        });
    }
    present
}

#[derive(Clone, Copy)]
pub struct ReceiveForm {
    pub lines: StoredValue<Vec<(TransferItem, RwSignal<String>)>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl ReceiveForm {
    pub fn new(transfer: &Transfer) -> Self {
        let lines = transfer
            .items
            .iter()
            .map(|i| (i.clone(), RwSignal::new(i.outstanding.to_string())))
            .collect();
        Self {
            lines: StoredValue::new(lines),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub async fn submit(self, api: &StoreClient, id: &str) -> Option<Transfer> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let mut lines = Vec::new();
        let mut total = 0i64;
        for (line, value) in self.lines.get_value() {
            match whole(&value.get_untracked()).filter(|n| *n >= 0) {
                Some(n) => {
                    total += i64::from(n);
                    lines.push(json!({ "line_id": line.id, "quantity_accepted": n }));
                }
                None => {
                    found.insert(line.id, t("product.stock_invalid").into());
                }
            }
        }
        let message = t("transfer.receive_error");
        if invalid(self.errors, self.error, found, message) {
            return None;
        }
        if total == 0 {
            self.error.set(Some(t("transfer.nothing_received").into()));
            return None;
        }
        match Call::new(
            "POST",
            path(id, "/stock_receipts"),
            Some(json!({ "items": lines })),
        )
        .send::<Receipt>(api)
        .await
        {
            Ok(receipt) => Some(receipt.stock_transfer),
            Err(err) => {
                fail(&err, self.errors, self.error, message, &[]);
                None
            }
        }
    }
}

pub async fn cancel(
    api: &StoreClient,
    id: &str,
    outcome: &str,
    reason: &str,
) -> Result<Transfer, ClientError> {
    let body = json!({ "on_in_transit": outcome, "reason": optional(reason) });
    Call::new("POST", path(id, "/cancel"), Some(body))
        .send(api)
        .await
}

pub fn cancel_message(outcome: &str) -> &'static str {
    if outcome == "write_off" {
        t("transfer.cancel_write_off")
    } else {
        t("transfer.cancel_restock")
    }
}

pub fn transfer_rows(
    rows: Vec<Transfer>,
    href: &dyn Fn(&str) -> String,
    timezone: &str,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|row| {
            let link = href(&format!("transfers/{}", encode(&row.id)));
            view! {
                <tr>
                    <td><a href=link>{row.number}</a></td>
                    <td><Badge status=row.status/></td>
                    <td><span class="clamp">{row.source_location_name}</span></td>
                    <td><span class="clamp">{row.destination_location_name}</span></td>
                    <td><span class="clamp">{row.reference.unwrap_or_else(|| t("options.none").into())}</span></td>
                    <td class="num">{row.quantity_shipped}</td>
                    <td><span class="eu-label">{date(&row.created_at, timezone)}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("transfer.heading"),
            t("col.status"),
            t("transfer.source"),
            t("transfer.destination"),
            t("transfer.reference"),
            t("transfer.units"),
            t("transfer.created"),
        ]>{body}</Table>
    }
}

pub fn transfers_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_stock");
    let query = use_query_map();
    let deleted = take_flag("deleted");
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let filtered =
        Signal::derive(move || !search.with(String::is_empty) || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = transfers_path(&search.get(), cursor.get().as_deref());
        async move { api.get::<Page<Transfer>>(&path).await }
    });
    let context = load_with(
        tenant.api.clone(),
        |api| async move { api::context(&api).await },
    );
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let create =
        move || view! { <LinkButton href=href("transfers?new") label=t("transfer.create")/> };
    let shown = list_action(list, writable, filtered);
    let nav = StoredValue::new(ctx);
    let go = move |to: &str| nav.with_value(|ctx| ctx.navigate(href(to)));
    let api = StoredValue::new(tenant.api.clone());
    let busy = RwSignal::new(false);

    let form_view = move || {
        if !creating.get() {
            return None;
        }
        let param = |key: &str| query.with_untracked(|q| q.get(key).filter(|v| !v.is_empty()));
        let form = CreateForm::default();
        let variant = param("variant_id");
        let prefilled = variant.is_some();
        form.variant.set_value(variant);
        let from = param("stock_location_id");
        let places = load_with(api.get_value(), |api| async move { locations(&api).await });
        let close = move || {
            view! {
                <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| go("transfers"))>
                    {t("common.close_form")}
                </Button>
            }
        };
        Some(view! {
            <form
                class="eu-card"
                aria-label=t("transfer.create")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    let api = api.get_value();
                    spawn_write(async move {
                        let created = form.submit(&api).await;
                        busy.try_set(false);
                        if let Some(transfer) = created {
                            list.reload();
                            if creating.try_get_untracked() == Some(true) {
                                go(&format!("transfers/{}?created", encode(&transfer.id)));
                            }
                        }
                    });
                }
            >
                <h2>{t("transfer.create")}</h2>
                {places.view_as(None, t("locations.loading"), t("locations.error"), move |rows: Vec<Location>| {
                    let options = location_options(&rows, true);
                    if options.len() < 2 {
                        return view! {
                            <p class="muted">{t("transfer.need_locations")}</p>
                            <div class="actions">{close()}</div>
                        }
                        .into_any();
                    }
                    if let Some(from) = from.as_ref().filter(|f| options.iter().any(|(id, _)| id == *f)) {
                        form.source.set(from.clone());
                        if let [only] = options.iter().filter(|(id, _)| id != from).collect::<Vec<_>>().as_slice() {
                            form.destination.set(only.0.clone());
                        }
                    }
                    view! {
                        <Banner message=form.error/>
                        <Show when=move || prefilled || form.destination.with(String::is_empty)>
                            <p class="eu-label">{if prefilled { t("transfer.create_prefilled") } else { t("transfer.create_help") }}</p>
                        </Show>
                        <div class="pair">
                            <Select
                                id="transfer-source"
                                label=t("transfer.source")
                                value=form.source
                                options=options.clone()
                                blank=t("stock.choose_location")
                                disabled=busy
                                error=error_for(form.errors, "source_location_id")
                            />
                            <Select
                                id="transfer-destination"
                                label=t("transfer.destination")
                                value=form.destination
                                options=options
                                blank=t("stock.choose_location")
                                disabled=busy
                                error=error_for(form.errors, "destination_location_id")
                            />
                        </div>
                        <div class="actions">
                            {close()}
                            <Button submit=true loading=busy>
                                {move || if busy.get() { t("transfer.creating") } else { t("transfer.create") }}
                            </Button>
                        </div>
                    }
                    .into_any()
                })}
                <Show when=move || !places.state.with(|s| matches!(s, Some(Ok(_))))>
                    <div class="actions">{close()}</div>
                </Show>
            </form>
        })
    };

    view! {
        <div class="stack page">
            <Header title=t("transfers.title")>{move || (shown.get() && !creating.get()).then(create)}</Header>
            {deleted.then(|| view! {
                <p class="banner" data-tone="success" role="status">{t("transfer.deleted")}</p>
            })}
            {form_view}
            <form
                class="search"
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
                <TextField id="search" label=t("transfers.search") value=input kind="search"/>
                <Button variant=ButtonVariant::Outline submit=true>{t("transfers.search_submit")}</Button>
            </form>
            {context.view_as(Some(7), t("transfers.loading"), t("transfers.error"), move |context| {
                list.view_as(Some(7), t("transfers.loading"), t("transfers.error"), move |page: Page<Transfer>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        if filtered.get_untracked() {
                            return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                        }
                        return view! {
                            <EmptyState heading=t("transfers.empty") body=t("transfers.empty_body")>
                                {move || (writable && !creating.get()).then(create)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {transfer_rows(page.data, &href, &context.timezone)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }
                    .into_any()
                })
            })}
        </div>
    }
}

pub fn transfer_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let id = ctx.id.clone().unwrap_or_default();
    let detail = {
        let id = id.clone();
        load_with(tenant.api.clone(), move |api| {
            let id = id.clone();
            async move {
                let transfer = api.get::<Transfer>(&path(&id, "")).await?;
                Ok((api::context(&api).await?.timezone, transfer))
            }
        })
    };
    let created = take_flag("created");
    let notice = RwSignal::new(created.then(|| saved(t("transfer.heading"))));
    let back = tenant.href("transfers");
    let nav = StoredValue::new(ctx);
    view! {
        <div class="stack page">
            <a href=back class="back">{t("transfer.back")}</a>
            <Banner message=notice tone="success"/>
            {detail.record_as(t("transfer.loading"), t("transfer.error"), move |(timezone, transfer): (String, Transfer)| {
                let page = Detail {
                    api: StoredValue::new(tenant.api.clone()),
                    permissions: StoredValue::new(tenant.permissions.clone()),
                    store: StoredValue::new(tenant.api.store_id().to_owned()),
                    id: StoredValue::new(transfer.id.clone()),
                    nav,
                    items: ItemsForm::new(&transfer),
                    transfer: RwSignal::new(transfer),
                    busy: RwSignal::new(None),
                    panel: RwSignal::new(None),
                    error: RwSignal::new(None),
                    notice,
                };
                page.view(timezone)
            })}
        </div>
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Save,
    Ship,
    Receive,
    Cancel,
    Delete,
}

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Receive,
    Cancel,
}

#[derive(Clone, Copy)]
struct Detail {
    api: StoredValue<StoreClient>,
    permissions: StoredValue<std::sync::Arc<Permissions>>,
    store: StoredValue<String>,
    id: StoredValue<String>,
    nav: StoredValue<RouteCtx>,
    items: ItemsForm,
    transfer: RwSignal<Transfer>,
    busy: RwSignal<Option<Action>>,
    panel: RwSignal<Option<Panel>>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
}

impl Detail {
    fn idle(self) -> bool {
        self.busy.get_untracked().is_none()
    }

    fn working(self) -> Signal<bool> {
        Signal::derive(move || self.busy.with(Option::is_some))
    }

    fn doing(self, action: Action) -> Signal<bool> {
        Signal::derive(move || self.busy.get() == Some(action))
    }

    /// Runs one write at a time and shows the transfer it returns.
    fn run<Fut>(self, action: Action, write: impl FnOnce(StoreClient, String) -> Fut)
    where
        Fut: Future<Output = Option<Transfer>> + 'static,
    {
        if !self.idle() {
            return;
        }
        self.busy.set(Some(action));
        self.error.set(None);
        self.notice.set(None);
        let pending = write(self.api.get_value(), self.id.get_value());
        spawn_write(async move {
            let next = pending.await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(None);
            if let Some(next) = next {
                self.panel.set(None);
                self.transfer.set(next);
                self.notice.set(Some(saved(t("transfer.heading"))));
            }
        });
    }

    fn save(self) {
        self.run(Action::Save, move |api, id| async move {
            self.items.save(&api, &id).await
        });
    }

    fn ship(self) {
        self.run(Action::Ship, move |api, id| async move {
            match self.items.ship(&api, &id).await {
                Ok(next) => Some(next),
                Err(ShipFailure::Items) => None,
                Err(ShipFailure::Refused { error, saved }) => {
                    if let Some(saved) = saved {
                        self.transfer.try_set(*saved);
                    }
                    self.error
                        .try_set(Some(stock_error(&error, t("transfer.ship_error"), &[])));
                    None
                }
            }
        });
    }

    fn delete(self) {
        self.run(Action::Delete, move |api, id| async move {
            match Call::new("DELETE", path(&id, ""), None)
                .send::<Value>(&api)
                .await
            {
                Ok(_) => {
                    if let Some(store) = self.store.try_get_value() {
                        self.nav.with_value(|ctx| {
                            ctx.navigate(store_href(&store, "transfers?deleted"))
                        });
                    }
                }
                Err(err) => {
                    self.error
                        .try_set(Some(stock_error(&err, t("transfer.delete_error"), &[])));
                }
            }
            None
        });
    }

    fn view(self, timezone: String) -> impl IntoView + use<> {
        let permissions = self.permissions.get_value();
        let confirm_delete = RwSignal::new(false);
        let working = self.working();
        let editable = {
            let p = permissions.clone();
            Memo::new(move |_| self.transfer.with(|t| t.can_edit(&p)))
        };
        let receivable = {
            let p = permissions.clone();
            Memo::new(move |_| self.transfer.with(|t| t.can_receive(&p)))
        };
        let number = self.transfer.with_untracked(|t| t.number.clone());
        let picks = permissions.can("read_products");
        view! {
            <header class="page-header top">
                <div class="stack tight">
                    <div class="order-number">
                        <h1 class="identifier" aria-label=format!("{} {number}", t("transfer.heading")) title=number.clone()>{number.clone()}</h1>
                        <CopyButton value=number label=t("transfer.copy")/>
                    </div>
                    <div class="actions start">{move || view! { <Badge status=self.transfer.with(|t| t.status.clone())/> }}</div>
                    <p class="breakable">
                        {move || self.transfer.with(|tr| t("transfer.route")
                            .replace("{from}", &tr.source_location_name)
                            .replace("{to}", &tr.destination_location_name))}
                    </p>
                </div>
                <div class="actions">
                    {move || editable.get().then(|| {
                        let shipping = self.doing(Action::Ship);
                        view! {
                            <Button disabled=working loading=shipping on_click=Callback::new(move |_| self.ship())>
                                {move || if shipping.get() { t("transfer.shipping") } else { t("transfer.ship") }}
                            </Button>
                        }
                    })}
                    {move || (receivable.get() && self.panel.get() != Some(Panel::Receive)).then(|| view! {
                        <Button disabled=working on_click=Callback::new(move |_| self.panel.set(Some(Panel::Receive)))>
                            {t("transfer.receive")}
                        </Button>
                    })}
                </div>
            </header>
            <Banner message=self.error/>
            <Show when=move || self.transfer.with(|t| t.editable)>
                <div class="notice"><EmptyState heading=t("transfer.empty") body=t("transfer.empty_body")/></div>
            </Show>
            <div class="editor">
                <div class="stack">
                    {move || match self.panel.get() {
                        Some(Panel::Receive) if receivable.get() => Some(self.receive_form().into_any()),
                        Some(Panel::Cancel) if receivable.get() => Some(self.cancel_form().into_any()),
                        _ => None,
                    }}
                    {move || if editable.get() {
                        self.items_form(picks).into_any()
                    } else {
                        self.transfer.with(item_table).into_any()
                    }}
                </div>
                <div class="stack">
                    <Card title=t("transfer.details")>
                        {move || self.transfer.with(|tr| {
                            let mut rows = vec![(t("transfer.created"), date(&tr.created_at, &timezone))];
                            if let Some(at) = &tr.shipped_at {
                                rows.push((t("movement.shipped"), date(at, &timezone)));
                            }
                            if let Some(at) = &tr.received_at {
                                rows.push((t("movement.received"), date(at, &timezone)));
                            }
                            rows.push((t("transfer.reference"), tr.reference.clone().unwrap_or_else(|| t("options.none").into())));
                            if let Some(notes) = &tr.notes {
                                rows.push((t("transfer.notes"), notes.clone()));
                            }
                            if let Some(reason) = &tr.close_reason {
                                rows.push((t("stock.reason"), reason.clone()));
                            }
                            rows.push((t("transfer.received_units"), format!("{} / {}", tr.quantity_received, tr.quantity_shipped)));
                            view! {
                                <dl class="totals">
                                    {rows.into_iter().map(|(label, value)| view! {
                                        <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div>
                                    }).collect_view()}
                                </dl>
                            }
                        })}
                        <Show when=move || editable.get()>
                            <div class="divider">
                                <Button variant=ButtonVariant::Destructive disabled=working loading=self.doing(Action::Delete) on_click=Callback::new(move |_| confirm_delete.set(true))>
                                    {t("transfer.delete")}
                                </Button>
                            </div>
                        </Show>
                        <Show when=move || receivable.get() && self.panel.get() != Some(Panel::Cancel)>
                            <div class="divider">
                                <Button variant=ButtonVariant::Destructive disabled=working on_click=Callback::new(move |_| self.panel.set(Some(Panel::Cancel)))>
                                    {t("transfer.cancel")}
                                </Button>
                            </div>
                        </Show>
                    </Card>
                </div>
            </div>
            <ConfirmDialog
                open=confirm_delete
                title=t("transfer.delete")
                message=t("transfer.delete_confirm")
                confirm_label=t("transfer.delete")
                dismiss_label=t("transfer.keep")
                destructive=true
                on_confirm=Callback::new(move |()| self.delete())
            />
        }
    }

    fn items_form(self, picks: bool) -> impl IntoView + use<> {
        let form = self.items;
        let working = self.working();
        let saving = self.doing(Action::Save);
        view! {
            <form
                class="eu-card"
                aria-label=t("transfer.items")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    self.save();
                }
            >
                <h2>{t("transfer.items")}</h2>
                <Banner message=form.error/>
                <Show when=move || saving.get()>
                    <p class="eu-label" role="status">{t("transfer.items_loading")}</p>
                </Show>
                <Show when=move || form.rows.with(Vec::is_empty)>
                    <EmptyState heading=t("transfer.items_empty") body=t("transfer.items_empty_body")/>
                </Show>
                <ul class="variant-list">
                    <For each=move || form.rows.get() key=|row| row.variant.get_value() let(row)>
                        {{
                            let variant = row.variant.get_value();
                            let (name, options, sku) = row.name.get_value();
                            let label = format!("{} {}", t("transfer.quantity_of"), row.label());
                            let remove = variant.clone();
                            view! {
                                <li class="variant">
                                    {variant_cell(view! { <strong>{name}</strong> }.into_any(), options, sku)}
                                    <div class="inline-row">
                                        <TextField
                                            id=format!("item-{variant}")
                                            label=label
                                            value=row.quantity
                                            kind="number"
                                            disabled=working
                                            error=error_for(form.errors, variant)
                                        />
                                        <button
                                            type="button"
                                            class="eu-button"
                                            data-variant="outline"
                                            aria-label=format!("{} {}", t("transfer.remove_item"), row.label())
                                            disabled=move || working.get()
                                            on:click=move |_| form.remove(&remove)
                                        >
                                            {t("transfer.remove_item")}
                                        </button>
                                    </div>
                                </li>
                            }
                        }}
                    </For>
                </ul>
                {if picks {
                    view! {
                        <VariantPicker
                            id="transfer-variant"
                            api=self.api.get_value()
                            permissions=self.permissions.get_value()
                            disabled=working
                            error=error_for(form.errors, "variant_id")
                            on_pick=Callback::new(move |pick: VariantPick| {
                                let field = format!("item-{}", pick.id);
                                focus_later(if form.add(pick) { field } else { "transfer-variant".into() });
                            })
                        />
                    }
                    .into_any()
                } else {
                    view! { <p class="eu-label">{t("picker.unavailable")}</p> }.into_any()
                }}
                <div class="actions">
                    <Button variant=ButtonVariant::Outline submit=true disabled=working loading=saving>
                        {move || if saving.get() { t("transfer.saving_items") } else { t("transfer.save_items") }}
                    </Button>
                </div>
            </form>
        }
    }

    fn receive_form(self) -> impl IntoView + use<> {
        let id = self.id.get_value();
        let fresh: Load<Transfer> = load_with(self.api.get_value(), move |api| {
            let id = id.clone();
            async move { api.get::<Transfer>(&path(&id, "")).await }
        });
        Effect::new(move |_| {
            let closed = fresh.state.with(|s| match s {
                Some(Ok(now)) if !now.in_flight() => Some(now.clone()),
                _ => None,
            });
            if let Some(now) = closed {
                self.transfer.set(now);
                self.panel.set(None);
                self.error.set(Some(t("transfer.already_closed").into()));
            }
        });
        let receiving = self.doing(Action::Receive);
        let working = self.working();
        let close = move || {
            view! {
                <Button variant=ButtonVariant::Outline disabled=working on_click=Callback::new(move |_| self.panel.set(None))>
                    {t("common.close_form")}
                </Button>
            }
        };
        view! {
            <section class="eu-card" aria-label=t("transfer.receive")>
                <h2>{t("transfer.receive")}</h2>
                {fresh.view_as(None, t("transfer.receive_loading"), t("transfer.error"), move |transfer: Transfer| {
                    if !transfer.in_flight() {
                        return ().into_any();
                    }
                    let form = ReceiveForm::new(&transfer);
                    let lines = form.lines.get_value().into_iter().map(|(line, value)| {
                        let label = format!("{} {}", t("transfer.accepted_of"), line.label());
                        let outstanding = format!("{} {}", t("transfer.outstanding"), line.outstanding);
                        let owed = line.outstanding;
                        view! {
                            <div class="variant-field">
                                <TextField
                                    id=format!("receive-{}", line.id)
                                    label=label
                                    value=value
                                    kind="number"
                                    disabled=working
                                    error=error_for(form.errors, line.id)
                                />
                                <span class="eu-label num">{outstanding}</span>
                                <Show when=move || value.with(|v| over_received(v, owed))>
                                    <p class="eu-field-error" role="status">{t("transfer.over_received")}</p>
                                </Show>
                            </div>
                        }
                    }).collect_view();
                    view! {
                        <form
                            class="stack"
                            aria-label=t("transfer.receive")
                            novalidate
                            on:submit=move |event| {
                                event.prevent_default();
                                self.run(Action::Receive, move |api, id| async move { form.submit(&api, &id).await });
                            }
                        >
                            <Banner message=form.error/>
                            <p class="eu-label">{t("transfer.receive_help")}</p>
                            {lines}
                            <div class="actions">
                                {close()}
                                <Button submit=true disabled=working loading=receiving>
                                    {move || if receiving.get() { t("transfer.receiving") } else { t("transfer.receive") }}
                                </Button>
                            </div>
                        </form>
                    }
                    .into_any()
                })}
                <Show when=move || !fresh.state.with(|s| matches!(s, Some(Ok(_))))>
                    <div class="actions">{close()}</div>
                </Show>
            </section>
        }
    }

    fn cancel_form(self) -> impl IntoView + use<> {
        let outcome = RwSignal::new(String::new());
        let reason = RwSignal::new(String::new());
        let errors = RwSignal::new(Fields::new());
        let error = RwSignal::new(None::<String>);
        let confirm = RwSignal::new(false);
        let working = self.working();
        let canceling = self.doing(Action::Cancel);
        let on_confirm = Callback::new(move |()| {
            let (outcome, reason) = (outcome.get_untracked(), reason.get_untracked());
            self.run(Action::Cancel, move |api, id| async move {
                match cancel(&api, &id, &outcome, &reason).await {
                    Ok(next) => Some(next),
                    Err(err) => {
                        fail(
                            &err,
                            errors,
                            error,
                            t("transfer.cancel_error"),
                            &["on_in_transit", "reason"],
                        );
                        if err.code() == "location_deleted" && outcome == "restock" {
                            error.try_set(Some(t("transfer.cancel_location_deleted").into()));
                        }
                        None
                    }
                }
            });
        });
        view! {
            <form
                class="eu-card"
                aria-label=t("transfer.cancel")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    errors.set(Fields::new());
                    error.set(None);
                    if outcome.get_untracked().is_empty() {
                        errors.set(Fields::from([("on_in_transit".into(), t("transfer.cancel_help").into())]));
                        return;
                    }
                    confirm.set(true);
                }
            >
                <h2>{t("transfer.cancel")}</h2>
                <Banner message=error/>
                <Show when=move || outcome.get().is_empty()>
                    <p class="eu-label">{t("transfer.cancel_help")}</p>
                </Show>
                <Choices
                    name="on-in-transit"
                    legend=t("transfer.outcome")
                    value=outcome
                    choices=vec![("restock".into(), t("transfer.restock").into()), ("write_off".into(), t("transfer.write_off").into())]
                    disabled=working
                    error=error_for(errors, "on_in_transit")
                />
                <TextField id="cancel-reason" label=t("transfer.reason_optional") value=reason disabled=working error=error_for(errors, "reason")/>
                <div class="actions">
                    <Button variant=ButtonVariant::Outline disabled=working on_click=Callback::new(move |_| self.panel.set(None))>
                        {t("common.close_form")}
                    </Button>
                    <Button variant=ButtonVariant::Destructive submit=true disabled=working loading=canceling>
                        {move || if canceling.get() { t("transfer.canceling") } else { t("transfer.cancel") }}
                    </Button>
                </div>
                {move || view! {
                    <ConfirmDialog
                        open=confirm
                        title=t("transfer.cancel")
                        message=cancel_message(&outcome.get())
                        confirm_label=t("transfer.cancel")
                        dismiss_label=t("transfer.keep")
                        destructive=true
                        on_confirm=on_confirm
                    />
                }}
            </form>
        }
    }
}

pub fn item_table(transfer: &Transfer) -> impl IntoView + use<> {
    let lines = transfer.items.clone();
    // The kernel reports outstanding units on closed transfers too.
    let moving = transfer.in_flight();
    let count = lines.len();
    let body = if lines.is_empty() {
        view! { <EmptyState heading=t("transfer.items_empty") body=t("transfer.items_empty_body")/> }.into_any()
    } else {
        let rows = lines
            .into_iter()
            .map(|line| view! {
                <tr>
                    <td class="wrap">
                        {variant_cell(view! { <strong>{line.variant_name}</strong> }.into_any(), line.options_text, line.variant_sku)}
                    </td>
                    <td class="num">{line.quantity_shipped}</td>
                    <td class="num">{line.quantity_received}</td>
                    {moving.then(|| view! { <td class="num">{line.outstanding}</td> })}
                </tr>
            })
            .collect_view();
        let mut columns = vec![t("order.item"), t("order.quantity"), t("movement.received")];
        if moving {
            columns.push(t("transfer.outstanding_col"));
        }
        view! {
            <p class="eu-label">{items(count)}</p>
            <Table columns=columns>{rows}</Table>
        }
        .into_any()
    };
    view! { <Card title=t("transfer.items")>{body}</Card> }
}
