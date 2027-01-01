//! Gift card and store credit screens.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, ErrorState, MoneyText, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::{self, Call, Context, Page, Retries, encode, optional, page_path};
use crate::customers::{Customer, customers_path};
use crate::inventory::{SEARCH, focus_later, invalid, list_action, saved};
use crate::locale::{items, t};
use crate::orders::is_zero;
use crate::product_form::is_price;
use crate::products::{load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, CopyButton, EmptyState, Fields, Header, LinkButton, Load, Pager, date,
    error_for, field_errors, known_error, spawn_write,
};

const CARDS: &str = "/gift_cards";
const CREDITS: &str = "/store_credits";
const GIFT_PAGE: &str = "loyalty/gift-cards";
const CREDIT_PAGE: &str = "loyalty/store-credits";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Named {
    pub id: String,
    pub email: String,
    pub full_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GiftCard {
    pub id: String,
    pub code: String,
    pub status: String,
    pub display_status: String,
    pub currency: String,
    pub amount: String,
    pub amount_used: String,
    pub amount_remaining: String,
    pub customer_id: Option<String>,
    #[serde(default)]
    pub customer: Option<Named>,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub can_be_deleted: bool,
    #[serde(default)]
    pub usage: Option<Vec<Usage>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Usage {
    pub id: String,
    pub order_id: Option<String>,
    pub amount: String,
    pub status: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StoreCredit {
    pub id: String,
    pub customer_id: Option<String>,
    #[serde(default)]
    pub customer: Option<Named>,
    pub currency: String,
    pub amount: String,
    pub amount_remaining: String,
    pub memo: Option<String>,
    #[serde(default)]
    pub editable: bool,
    pub created_at: String,
}

impl GiftCard {
    /// Unused cards have taken nothing and hold nothing.
    pub fn unused(&self) -> bool {
        is_zero(&self.amount_used) && self.usage.as_ref().is_none_or(Vec::is_empty)
    }

    pub fn can_edit(&self, permissions: &Permissions) -> bool {
        permissions.can("write_gift_cards") && self.status != "canceled" && self.unused()
    }

    pub fn can_cancel(&self, permissions: &Permissions) -> bool {
        // The kernel releases an open hold and then cancels. Edit stays off while that hold exists.
        permissions.can("write_gift_cards") && self.status == "active" && self.can_be_deleted
    }

    pub fn can_delete(&self, permissions: &Permissions) -> bool {
        permissions.can("write_gift_cards") && self.can_be_deleted
    }
}

impl StoreCredit {
    pub fn can_delete(&self, permissions: &Permissions) -> bool {
        permissions.can("write_store_credits") && self.editable
    }
}

pub fn cards_path(search: &str, cursor: Option<&str>) -> String {
    page_path(CARDS, &[(SEARCH, search)], cursor)
}

pub fn card_path(id: &str) -> String {
    format!("{CARDS}/{}", encode(id))
}

pub fn credits_path(cursor: Option<&str>) -> String {
    page_path(CREDITS, &[], cursor)
}

pub fn customer_credits_path(customer: &str, cursor: Option<&str>) -> String {
    page_path(
        &format!("/customers/{}/store_credits", encode(customer)),
        &[],
        cursor,
    )
}

fn credit_path(customer: &str, id: &str) -> String {
    format!(
        "/customers/{}/store_credits/{}",
        encode(customer),
        encode(id)
    )
}

fn day(value: &Option<String>) -> String {
    value
        .as_deref()
        .and_then(|at| at.get(..10))
        .unwrap_or_default()
        .to_owned()
}

fn code_ok(value: &str) -> bool {
    let value = value.trim();
    value.is_empty()
        || (value.chars().count() <= 64
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

fn positive(value: &str) -> bool {
    is_price(value) && !is_zero(value)
}

/// The banner text for a failed stored-value write.
pub fn loyalty_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    known_error(
        err,
        &[
            ("code_taken", t("error.code_taken")),
            ("cannot_change_once_used", t("error.gift_card_used")),
            ("cannot_destroy_used_gift_card", t("error.gift_card_used")),
            ("store_credit_in_use", t("error.store_credit_in_use")),
        ],
        banner,
        shown,
    )
}

fn refuse(errors: RwSignal<Fields>, banner: RwSignal<Option<String>>, err: &ClientError, message: &str, shown: &[&str]) {
    let mut fields = field_errors(err);
    if err.code() == "code_taken" {
        fields.insert("code".into(), t("error.code_taken").into());
    }
    errors.try_set(fields);
    banner.try_set(Some(loyalty_error(err, message, shown)));
}

/// Gift card issue and unused-card edit.
#[derive(Clone, Copy)]
pub struct CardForm {
    pub amount: RwSignal<String>,
    pub code: RwSignal<String>,
    pub expires: RwSignal<String>,
    pub customer: RwSignal<Option<Named>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    editing: StoredValue<Option<GiftCard>>,
}

impl CardForm {
    pub fn new(card: Option<&GiftCard>) -> Self {
        let form = Self {
            amount: RwSignal::new(card.map(|c| c.amount.clone()).unwrap_or_default()),
            code: RwSignal::new(card.map(|c| c.code.clone()).unwrap_or_default()),
            expires: RwSignal::new(card.map(|c| day(&c.expires_at)).unwrap_or_default()),
            customer: RwSignal::new(card.and_then(|c| c.customer.clone())),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            editing: StoredValue::new(card.cloned()),
        };
        form
    }

    pub fn call(self) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let amount = self.amount.get_untracked();
        let code = self.code.get_untracked();
        let expires = self.expires.get_untracked();
        if !positive(&amount) {
            found.insert("amount".into(), t("loyalty.amount_invalid").into());
        }
        if !code_ok(&code) {
            found.insert("code".into(), t("loyalty.code_invalid").into());
        }
        if !expires.trim().is_empty() && expires.trim().len() != 10 {
            found.insert("expires_at".into(), t("loyalty.expires_invalid").into());
        }
        if invalid(
            self.errors,
            self.error,
            found,
            t("gift.save_error"),
        ) {
            return None;
        }
        let customer = self.customer.get_untracked().map(|c| c.id);
        let Some(stored) = self.editing.get_value() else {
            let mut body = Map::new();
            body.insert("amount".into(), json!(amount.trim()));
            if let Some(code) = optional(&code) {
                body.insert("code".into(), json!(code));
            }
            if let Some(expires) = optional(&expires) {
                body.insert("expires_at".into(), json!(expires));
            }
            if let Some(customer) = customer {
                body.insert("customer_id".into(), json!(customer));
            }
            return Some(Call::new("POST", CARDS, Some(Value::Object(body))));
        };
        let mut body = Map::new();
        if amount.trim() != stored.amount {
            body.insert("amount".into(), json!(amount.trim()));
        }
        if optional(&code).is_some_and(|code| code != stored.code) {
            body.insert("code".into(), json!(code.trim()));
        }
        if expires.trim() != day(&stored.expires_at) {
            body.insert(
                "expires_at".into(),
                optional(&expires).map_or(Value::Null, |v| json!(v)),
            );
        }
        if customer.as_deref() != stored.customer_id.as_deref() {
            body.insert(
                "customer_id".into(),
                customer.map_or(Value::Null, |id| json!(id)),
            );
        }
        Some(Call::new(
            "PATCH",
            card_path(&stored.id),
            Some(Value::Object(body)),
        ))
    }

    pub async fn submit(self, api: &StoreClient, retries: Retries) -> Option<GiftCard> {
        let call = self.call()?;
        if call.method == "PATCH" && call.body == Some(json!({})) {
            return api.get(&call.path).await.ok();
        }
        match retries.send::<GiftCard>(api, call).await {
            Ok(card) => Some(card),
            Err(err) => {
                refuse(
                    self.errors,
                    self.error,
                    &err,
                    t("gift.save_error"),
                    &["amount", "code", "expires_at", "customer_id"],
                );
                None
            }
        }
    }

    pub fn fields(self, busy: Signal<bool>, api: StoreClient, permissions: std::sync::Arc<Permissions>) -> impl IntoView + use<> {
        view! {
            <Banner message=self.error/>
            <Show when=move || busy.get()>
                <p class="eu-label" role="status">{t("gift.form_loading")}</p>
            </Show>
            <Show when=move || self.amount.with(String::is_empty)>
                <p class="eu-label">{t("gift.form_help")}</p>
            </Show>
            <TextField id="gift-amount" label=t("loyalty.amount") value=self.amount kind="text" disabled=busy error=error_for(self.errors, "amount")/>
            <TextField id="gift-code" label=t("gift.code_optional") value=self.code kind="text" disabled=busy error=error_for(self.errors, "code")/>
            <TextField id="gift-expires" label=t("gift.expires_optional") value=self.expires kind="date" disabled=busy error=error_for(self.errors, "expires_at")/>
            {customer_field(self.customer, busy, api, permissions, false, error_for(self.errors, "customer_id"))}
        }
    }
}

/// Store credit issue form.
#[derive(Clone, Copy)]
pub struct CreditForm {
    pub amount: RwSignal<String>,
    pub memo: RwSignal<String>,
    pub customer: RwSignal<Option<Named>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    locked: bool,
}

impl CreditForm {
    pub fn new(customer: Option<Named>) -> Self {
        Self {
            amount: RwSignal::new(String::new()),
            memo: RwSignal::new(String::new()),
            locked: customer.is_some(),
            customer: RwSignal::new(customer),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn call(self) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let amount = self.amount.get_untracked();
        let memo = self.memo.get_untracked();
        let customer = self.customer.get_untracked();
        if customer.is_none() {
            found.insert("customer_id".into(), t("credit.customer_required").into());
        }
        if !positive(&amount) {
            found.insert("amount".into(), t("loyalty.amount_invalid").into());
        }
        if memo.chars().count() > 500 {
            found.insert("memo".into(), t("credit.memo_long").into());
        }
        if invalid(self.errors, self.error, found, t("credit.save_error")) {
            return None;
        }
        let customer = customer?;
        let mut body = Map::new();
        body.insert("amount".into(), json!(amount.trim()));
        if let Some(memo) = optional(&memo) {
            body.insert("memo".into(), json!(memo));
        }
        Some(Call::new(
            "POST",
            format!("/customers/{}/store_credits", encode(&customer.id)),
            Some(Value::Object(body)),
        ))
    }

    pub async fn submit(self, api: &StoreClient, retries: Retries) -> Option<StoreCredit> {
        let call = self.call()?;
        match retries.send::<StoreCredit>(api, call).await {
            Ok(credit) => Some(credit),
            Err(err) => {
                refuse(
                    self.errors,
                    self.error,
                    &err,
                    t("credit.save_error"),
                    &["amount", "memo", "customer_id"],
                );
                None
            }
        }
    }

    pub fn fields(self, busy: Signal<bool>, api: StoreClient, permissions: std::sync::Arc<Permissions>) -> impl IntoView + use<> {
        view! {
            <Banner message=self.error/>
            <Show when=move || busy.get()>
                <p class="eu-label" role="status">{t("credit.form_loading")}</p>
            </Show>
            <Show when=move || self.amount.with(String::is_empty) && self.customer.with(Option::is_none)>
                <p class="eu-label">{t("credit.form_help")}</p>
            </Show>
            {if self.locked {
                view! {
                    <p class="eu-label">{move || self.customer.with(|c| c.as_ref().map(|c| c.email.clone()).unwrap_or_default())}</p>
                }
                .into_any()
            } else {
                customer_field(self.customer, busy, api, permissions, true, error_for(self.errors, "customer_id")).into_any()
            }}
            <TextField id="credit-amount" label=t("loyalty.amount") value=self.amount kind="text" disabled=busy error=error_for(self.errors, "amount")/>
            <TextField id="credit-memo" label=t("credit.memo_optional") value=self.memo kind="text" disabled=busy error=error_for(self.errors, "memo")/>
        }
    }
}

fn customer_field(
    chosen: RwSignal<Option<Named>>,
    busy: Signal<bool>,
    api: StoreClient,
    permissions: std::sync::Arc<Permissions>,
    required: bool,
    error: Signal<Option<String>>,
) -> impl IntoView {
    if !permissions.can("read_customers") {
        return view! {
            <p class="eu-label">{t(if required { "credit.customers_hidden" } else { "gift.customers_hidden" })}</p>
        }
        .into_any();
    }
    let input = RwSignal::new(String::new());
    let term = Memo::new(move |_| {
        input.with(|v| {
            let v = v.trim();
            (v.chars().count() >= 2).then(|| v.to_owned())
        })
    });
    let found = load_with(api, move |api| {
        let path = customers_path(&term.get().unwrap_or_default(), None);
        async move { api.get::<Page<Customer>>(&path).await }
    });
    view! {
        <div class="stack tight">
            {move || chosen.get().map(|c| view! {
                <p>
                    {c.email.clone()}
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| chosen.set(None))>
                        {t("loyalty.clear_customer")}
                    </Button>
                </p>
            })}
            <TextField
                id="loyalty-customer"
                label=t(if required { "credit.customer" } else { "gift.customer_optional" })
                value=input
                kind="search"
                disabled=busy
                error=error
            />
            {move || {
                if chosen.with(Option::is_some) || term.with(Option::is_none) {
                    return ().into_any();
                }
                found.view_as(Some(1), t("loyalty.customers_loading"), t("loyalty.customers_error"), move |page: Page<Customer>| {
                    if page.data.is_empty() {
                        return view! { <p class="eu-label" role="status">{t("loyalty.customers_none")}</p> }.into_any();
                    }
                    view! {
                        <ul class="picks" aria-label=t("loyalty.customers_results")>
                            {page.data.into_iter().map(|c| {
                                let named = Named { id: c.id, email: c.email.clone(), full_name: c.full_name };
                                view! {
                                    <li>
                                        <button type="button" class="eu-button" data-variant="outline" disabled=move || busy.get()
                                            on:click=move |_| {
                                                chosen.set(Some(named.clone()));
                                                input.set(String::new());
                                            }>
                                            {c.email}
                                        </button>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                }).into_any()
            }}
        </div>
    }
    .into_any()
}

pub fn card_rows(rows: Vec<GiftCard>, href: &dyn Fn(&str) -> String, timezone: &str) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|card| {
            let link = href(&format!("{GIFT_PAGE}?edit={}", encode(&card.id)));
            let customer = card
                .customer
                .map(|c| c.email)
                .unwrap_or_else(|| t("options.none").into());
            let expires = card
                .expires_at
                .as_deref()
                .map_or_else(|| t("options.none").into(), |at| date(at, timezone));
            view! {
                <tr>
                    <td><a class="clamp identifier" href=link>{card.code}</a></td>
                    <td><Badge status=card.display_status/></td>
                    <td><MoneyText amount=card.amount currency=card.currency.clone()/></td>
                    <td><MoneyText amount=card.amount_remaining currency=card.currency/></td>
                    <td><span class="clamp">{customer}</span></td>
                    <td><span class="eu-label">{expires}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("promotion.code_col"),
            t("col.status"),
            t("loyalty.amount"),
            t("loyalty.remaining"),
            t("customers.record"),
            t("gift.expires"),
        ]>{body}</Table>
    }
}

pub fn credit_rows(
    rows: Vec<StoreCredit>,
    timezone: &str,
    writable: bool,
    on_delete: Callback<StoreCredit>,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|credit| {
            let customer = credit
                .customer
                .as_ref()
                .map(|c| c.email.clone())
                .unwrap_or_else(|| t("options.none").into());
            let memo = credit
                .memo
                .clone()
                .unwrap_or_else(|| t("options.none").into());
            let issued = date(&credit.created_at, timezone);
            let delete = credit.editable && writable;
            let row = credit.clone();
            view! {
                <tr>
                    <td><span class="clamp">{customer}</span></td>
                    <td><MoneyText amount=credit.amount currency=credit.currency.clone()/></td>
                    <td><MoneyText amount=credit.amount_remaining currency=credit.currency/></td>
                    <td><span class="clamp">{memo}</span></td>
                    <td><span class="eu-label">{issued}</span></td>
                    {writable.then(|| view! {
                        <td>
                            {delete.then(|| view! {
                                <Button variant=ButtonVariant::Destructive on_click=Callback::new(move |_| on_delete.run(row.clone()))>
                                    {t("credit.delete")}
                                </Button>
                            })}
                        </td>
                    })}
                </tr>
            }
        })
        .collect_view();
    let mut columns = vec![
        t("customers.record"),
        t("loyalty.amount"),
        t("loyalty.remaining"),
        t("credit.note"),
        t("credit.issued"),
    ];
    if writable {
        columns.push(t("col.actions"));
    }
    view! { <Table columns=columns>{body}</Table> }
}

pub fn gift_cards_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_gift_cards");
    let query = use_query_map();
    let notice = RwSignal::new(None::<String>);
    let panel = Memo::new(move |_| {
        query.with(|q| match q.get("edit").filter(|id| !id.is_empty()) {
            Some(id) => Some(Panel::Card(id)),
            None => (writable && q.get("new").is_some()).then_some(Panel::New),
        })
    });
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let filtered =
        Signal::derive(move || !search.with(String::is_empty) || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = cards_path(&search.get(), cursor.get().as_deref());
        async move { api.get::<Page<GiftCard>>(&path).await }
    });
    let context = load_with(tenant.api.clone(), |api| async move { api::context(&api).await });
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let issue = move || view! { <LinkButton href=href(&format!("{GIFT_PAGE}?new")) label=t("gift.issue")/> };
    let shown = list_action(list, writable, filtered);
    let nav = StoredValue::new(ctx);
    let go = move |to: &str| nav.with_value(|ctx| ctx.navigate(href(to)));
    let api = StoredValue::new(tenant.api.clone());
    let permissions = StoredValue::new(tenant.permissions.clone());
    let busy = RwSignal::new(false);
    let retries = Retries::new();
    let close = move || {
        view! {
            <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| go(GIFT_PAGE))>
                {t("common.close_form")}
            </Button>
        }
    };

    view! {
        <div class="stack page">
            <Header title=t("gift.title")>
                {move || (shown.get() && panel.with(Option::is_none)).then(issue)}
            </Header>
            <Banner message=notice tone="success"/>
            {move || match panel.get() {
                Some(Panel::New) => {
                    notice.set(None);
                    let form = CardForm::new(None);
                    focus_later("gift-amount".into());
                    Some(view! {
                        <Card title=t("gift.issue")>
                            <form class="stack" aria-label=t("gift.issue") novalidate
                                on:submit=move |event| {
                                    event.prevent_default();
                                    if busy.get_untracked() { return; }
                                    busy.set(true);
                                    let api = api.get_value();
                                    spawn_write(async move {
                                        let created = form.submit(&api, retries).await;
                                        busy.try_set(false);
                                        if let Some(card) = created {
                                            list.restart(cursor);
                                            notice.try_set(Some(saved(t("gift.record"))));
                                            go(&format!("{GIFT_PAGE}?edit={}", encode(&card.id)));
                                        }
                                    });
                                }
                            >
                                {form.fields(busy.into(), api.get_value(), permissions.get_value())}
                                <div class="actions">
                                    {close()}
                                    <Button submit=true loading=busy>
                                        {move || if busy.get() { t("gift.issuing") } else { t("gift.issue") }}
                                    </Button>
                                </div>
                            </form>
                        </Card>
                    }.into_any())
                }
                Some(Panel::Card(id)) => Some(card_detail(api.get_value(), permissions.get_value(), id, retries, nav, store, list, cursor, notice).into_any()),
                None => None,
            }}
            <form class="search" role="search" on:submit=move |event| {
                event.prevent_default();
                let term = input.get_untracked().trim().to_owned();
                if term == search.get_untracked() && cursor.with_untracked(Option::is_none) {
                    list.reload();
                } else {
                    cursor.set(None);
                    search.set(term);
                }
            }>
                <TextField id="search" label=t("gift.search") value=input kind="search"/>
                <Button variant=ButtonVariant::Outline submit=true>{t("gift.search_submit")}</Button>
            </form>
            {context.view_as(Some(6), t("gift.loading"), t("gift.error"), move |context: Context| {
                list.view_as(Some(6), t("gift.loading"), t("gift.error"), move |page: Page<GiftCard>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        if filtered.get_untracked() {
                            return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                        }
                        return view! {
                            <EmptyState heading=t("gift.empty") body=t("gift.empty_body")>
                                {move || (writable && panel.with(Option::is_none)).then(issue)}
                            </EmptyState>
                        }.into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {card_rows(page.data, &href, &context.timezone)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }.into_any()
                })
            })}
        </div>
    }
}

#[derive(Clone, PartialEq)]
enum Panel {
    New,
    Card(String),
}

fn card_detail(
    api: StoreClient,
    permissions: std::sync::Arc<Permissions>,
    id: String,
    retries: Retries,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    list: Load<Page<GiftCard>>,
    cursor: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
) -> impl IntoView {
    let path = card_path(&id);
    let detail = load_with(api.clone(), move |api| {
        let path = path.clone();
        async move {
            let card = api.get::<GiftCard>(&path).await?;
            Ok((api::context(&api).await?, card))
        }
    });
    let reads_orders = permissions.can("read_orders");
    view! {
        {detail.record_as(t("gift.detail_loading"), t("gift.detail_error"), move |(context, card): (Context, GiftCard)| {
            card_view(api.clone(), permissions.clone(), context, card, retries, nav, store, list, cursor, notice, reads_orders)
        })}
    }
}

fn card_view(
    api: StoreClient,
    permissions: std::sync::Arc<Permissions>,
    context: Context,
    card: GiftCard,
    retries: Retries,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    list: Load<Page<GiftCard>>,
    cursor: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    reads_orders: bool,
) -> AnyView {
    let current = RwSignal::new(card);
    let editing = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let canceling = RwSignal::new(false);
    let deleting = RwSignal::new(false);
    let api = StoredValue::new(api);
    let permissions = StoredValue::new(permissions);
    let timezone = StoredValue::new(context.timezone);
    let go = move |to: &str| {
        let href = store.with_value(|s| store_href(s, to));
        nav.with_value(|ctx| ctx.navigate(href));
    };
    let cancel = Callback::new(move |()| {
        let id = current.with_untracked(|c| c.id.clone());
        busy.set(true);
        error.set(None);
        let api = api.get_value();
        spawn_write(async move {
            let call = Call::new("POST", format!("{}/cancel", card_path(&id)), None);
            match retries.send::<GiftCard>(&api, call).await {
                Ok(card) => {
                    current.try_set(card);
                    notice.try_set(Some(t("gift.canceled").into()));
                    list.restart(cursor);
                }
                Err(err) => {
                    if let Ok(card) = api.get::<GiftCard>(&card_path(&id)).await {
                        current.try_set(card);
                    }
                    error.try_set(Some(loyalty_error(&err, t("gift.cancel_error"), &[])));
                }
            }
            busy.try_set(false);
        });
    });
    let remove = Callback::new(move |()| {
        let id = current.with_untracked(|c| c.id.clone());
        busy.set(true);
        error.set(None);
        let api = api.get_value();
        spawn_write(async move {
            let call = Call::new("DELETE", card_path(&id), None);
            match retries.send::<Value>(&api, call).await {
                Ok(_) => {
                    list.restart(cursor);
                    notice.try_set(Some(t("gift.deleted").into()));
                    go(GIFT_PAGE);
                }
                Err(err) if err.status() == Some(404) => {
                    list.restart(cursor);
                    notice.try_set(Some(t("gift.deleted").into()));
                    go(GIFT_PAGE);
                }
                Err(err) => {
                    error.try_set(Some(loyalty_error(&err, t("gift.delete_error"), &[])));
                }
            }
            busy.try_set(false);
        });
    });
    view! {
        <Card title=t("gift.record")>
            <Banner message=error/>
            {move || {
                let card = current.get();
                if editing.get() && card.can_edit(&permissions.get_value()) {
                    let form = CardForm::new(Some(&card));
                    return view! {
                        <form class="stack" aria-label=t("gift.save") novalidate
                            on:submit=move |event| {
                                event.prevent_default();
                                if busy.get_untracked() { return; }
                                busy.set(true);
                                let api = api.get_value();
                                spawn_write(async move {
                                    if let Some(next) = form.submit(&api, retries).await {
                                        current.try_set(next);
                                        editing.try_set(false);
                                        notice.try_set(Some(saved(t("gift.record"))));
                                        list.restart(cursor);
                                    }
                                    busy.try_set(false);
                                });
                            }
                        >
                            {form.fields(busy.into(), api.get_value(), permissions.get_value())}
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| editing.set(false))>
                                    {t("common.close_form")}
                                </Button>
                                <Button submit=true loading=busy>
                                    {move || if busy.get() { t("gift.saving") } else { t("gift.save") }}
                                </Button>
                            </div>
                        </form>
                    }.into_any();
                }
                let usage = card.usage.clone().unwrap_or_default();
                let customer = card.customer.as_ref().map(|c| c.email.clone()).unwrap_or_else(|| t("options.none").into());
                let expires = card.expires_at.as_deref().map(|at| timezone.with_value(|tz| date(at, tz))).unwrap_or_else(|| t("options.none").into());
                let perms = permissions.get_value();
                view! {
                    <div class="order-number">
                        <CopyButton value=card.code.clone() label=t("gift.copy_code")/>
                    </div>
                    <p class="identifier">{card.code.clone()}</p>
                    <dl class="totals">
                        <div><dt class="eu-label">{t("col.status")}</dt><dd><Badge status=card.display_status.clone()/></dd></div>
                        <div><dt class="eu-label">{t("loyalty.amount")}</dt><dd><MoneyText amount=card.amount.clone() currency=card.currency.clone()/></dd></div>
                        <div><dt class="eu-label">{t("loyalty.remaining")}</dt><dd><MoneyText amount=card.amount_remaining.clone() currency=card.currency.clone()/></dd></div>
                        <div><dt class="eu-label">{t("customers.record")}</dt><dd class="breakable">{customer}</dd></div>
                        <div><dt class="eu-label">{t("gift.expires")}</dt><dd>{expires}</dd></div>
                    </dl>
                    {if usage.is_empty() {
                        view! { <EmptyState heading=t("gift.usage_empty") body=t("gift.usage_empty_body")/> }.into_any()
                    } else {
                        view! {
                            <ul class="variant-list">
                                {usage.into_iter().map(|row| {
                                    let when = timezone.with_value(|tz| date(&row.created_at, tz));
                                    let order = row.order_id.filter(|_| reads_orders);
                                    view! {
                                        <li class="variant">
                                            <MoneyText amount=row.amount currency=card.currency.clone()/>
                                            <span class="eu-label">{row.status}</span>
                                            <span class="eu-label">{when}</span>
                                            {order.map(|id| view! { <span class="eu-label">{id}</span> })}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }.into_any()
                    }}
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| go(GIFT_PAGE))>{t("gift.back")}</Button>
                        {card.can_edit(&perms).then(|| view! {
                            <Button disabled=busy on_click=Callback::new(move |_| editing.set(true))>{t("gift.edit")}</Button>
                        })}
                        {card.can_cancel(&perms).then(|| view! {
                            <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| canceling.set(true))>
                                {t("gift.cancel")}
                            </Button>
                        })}
                        {card.can_delete(&perms).then(|| view! {
                            <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| deleting.set(true))>
                                {t("gift.delete")}
                            </Button>
                        })}
                    </div>
                    <ConfirmDialog
                        open=canceling
                        title=t("gift.cancel")
                        message=t("gift.cancel_confirm")
                        confirm_label=t("gift.cancel")
                        dismiss_label=t("gift.keep")
                        destructive=true
                        on_confirm=cancel
                    />
                    <ConfirmDialog
                        open=deleting
                        title=t("gift.delete")
                        message=t("gift.delete_confirm")
                        confirm_label=t("gift.delete")
                        dismiss_label=t("gift.keep_card")
                        destructive=true
                        on_confirm=remove
                    />
                }.into_any()
            }}
        </Card>
    }
    .into_any()
}

fn issue_form(
    customer: Option<Named>,
    api: StoredValue<StoreClient>,
    permissions: StoredValue<std::sync::Arc<Permissions>>,
    busy: RwSignal<bool>,
    retries: Retries,
    notice: RwSignal<Option<String>>,
    list: Load<Page<StoreCredit>>,
    cursor: RwSignal<Option<String>>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
) -> AnyView {
    let go = move |to: &str| {
        let href = store.with_value(|s| store_href(s, to));
        nav.with_value(|ctx| ctx.navigate(href));
    };
    let form = CreditForm::new(customer);
    focus_later(if form.locked { "credit-amount".into() } else { "loyalty-customer".into() });
    view! {
        <Card title=t("credit.issue")>
            <form class="stack" aria-label=t("credit.issue") novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() { return; }
                    busy.set(true);
                    let api = api.get_value();
                    spawn_write(async move {
                        if form.submit(&api, retries).await.is_some() {
                            notice.try_set(Some(saved(t("credit.record"))));
                            list.restart(cursor);
                            go(CREDIT_PAGE);
                        }
                        busy.try_set(false);
                    });
                }
            >
                {form.fields(busy.into(), api.get_value(), permissions.get_value())}
                <div class="actions">
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| go(CREDIT_PAGE))>
                        {t("common.close_form")}
                    </Button>
                    <Button submit=true loading=busy>
                        {move || if busy.get() { t("credit.issuing") } else { t("credit.issue") }}
                    </Button>
                </div>
            </form>
        </Card>
    }
    .into_any()
}

pub fn store_credits_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_store_credits");
    let query = use_query_map();
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let preset = query.with_untracked(|q| q.get("customer").filter(|id| !id.is_empty()));
    let cursor = RwSignal::new(None::<String>);
    let list = load_with(tenant.api.clone(), move |api| {
        let path = credits_path(cursor.get().as_deref());
        async move { api.get::<Page<StoreCredit>>(&path).await }
    });
    let context = load_with(tenant.api.clone(), |api| async move { api::context(&api).await });
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let issue = move || view! { <LinkButton href=href(&format!("{CREDIT_PAGE}?new")) label=t("credit.issue")/> };
    let shown = Signal::derive(move || {
        writable
            && list.state.with(|s| match s {
                None => false,
                Some(Ok(page)) => !page.data.is_empty() || cursor.with(Option::is_some),
                Some(Err(_)) => true,
            })
    });
    let nav = StoredValue::new(ctx);
    let api = StoredValue::new(tenant.api.clone());
    let permissions = StoredValue::new(tenant.permissions.clone());
    let busy = RwSignal::new(false);
    let retries = Retries::new();
    let notice = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(None::<StoreCredit>);
    let confirm = RwSignal::new(false);
    let preset_customer = preset.clone();
    let named = preset.map(|id| {
        load_with(tenant.api.clone(), move |api| {
            let path = format!("/customers/{}", encode(&id));
            async move {
                let c = api.get::<Customer>(&path).await?;
                Ok(Named { id: c.id, email: c.email, full_name: c.full_name })
            }
        })
    });

    let remove = Callback::new(move |credit: StoreCredit| {
        pending.set(Some(credit));
        confirm.set(true);
    });
    let destroy = Callback::new(move |()| {
        let Some(credit) = pending.get_untracked() else { return };
        let Some(customer) = credit.customer_id.clone() else { return };
        busy.set(true);
        error.set(None);
        let api = api.get_value();
        spawn_write(async move {
            let call = Call::new("DELETE", credit_path(&customer, &credit.id), None);
            match retries.send::<Value>(&api, call).await {
                Ok(_) => {
                    notice.try_set(Some(t("credit.deleted").into()));
                    list.restart(cursor);
                }
                Err(err) if err.status() == Some(404) => {
                    notice.try_set(Some(t("credit.deleted").into()));
                    list.restart(cursor);
                }
                Err(err) => {
                    error.try_set(Some(loyalty_error(&err, t("credit.delete_error"), &[])));
                }
            }
            busy.try_set(false);
            confirm.try_set(false);
        });
    });

    view! {
        <div class="stack page">
            <Header title=t("credit.title")>
                {move || (shown.get() && !creating.get()).then(issue)}
            </Header>
            <Banner message=notice tone="success"/>
            <Banner message=error/>
            {move || creating.get().then(|| {
                notice.set(None);
                let close = move || view! {
                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                        let href = store.with_value(|s| store_href(s, CREDIT_PAGE));
                        nav.with_value(|ctx| ctx.navigate(href));
                    })>
                        {t("common.close_form")}
                    </Button>
                };
                if preset_customer.is_some() {
                    let Some(load) = named else {
                        return ().into_any();
                    };
                    return match load.state.get() {
                        None => view! {
                            <Card title=t("credit.issue")>
                                <p class="eu-label" role="status">{t("credit.form_loading")}</p>
                            </Card>
                        }.into_any(),
                        Some(Err(_)) => view! {
                            <Card title=t("credit.issue")>
                                <ErrorState message=t("credit.customer_load_error") on_retry=Callback::new(move |_| load.reload())/>
                                <div class="actions">{close()}</div>
                            </Card>
                        }.into_any(),
                        Some(Ok(customer)) => issue_form(Some(customer), api, permissions, busy, retries, notice, list, cursor, nav, store),
                    };
                }
                issue_form(None, api, permissions, busy, retries, notice, list, cursor, nav, store)
            })}
            {context.view_as(Some(5), t("credit.loading"), t("credit.error"), move |context: Context| {
                list.view_as(Some(5), t("credit.loading"), t("credit.error"), move |page: Page<StoreCredit>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        return view! {
                            <EmptyState heading=t("credit.empty") body=t("credit.empty_body")>
                                {move || (writable && !creating.get()).then(issue)}
                            </EmptyState>
                        }.into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {credit_rows(page.data, &context.timezone, writable, remove)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }.into_any()
                })
            })}
            {writable.then(|| view! {
                <ConfirmDialog
                    open=confirm
                    title=t("credit.delete")
                    message=t("credit.delete_confirm")
                    confirm_label=t("credit.delete")
                    dismiss_label=t("credit.keep")
                    destructive=true
                    on_confirm=destroy
                />
            })}
        </div>
    }
}

/// Store credit on a customer, using the same list as the loyalty page.
pub fn customer_credits(
    api: StoreClient,
    customer: Named,
    permissions: std::sync::Arc<Permissions>,
    timezone: String,
    href: impl Fn(&str) -> String + Copy + 'static,
) -> impl IntoView {
    let writable = permissions.can("write_store_credits");
    let cursor = RwSignal::new(None::<String>);
    let id = customer.id.clone();
    let list = load_with(api.clone(), move |api| {
        let path = customer_credits_path(&id, cursor.get().as_deref());
        async move { api.get::<Page<StoreCredit>>(&path).await }
    });
    let retries = Retries::new();
    let notice = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let pending = RwSignal::new(None::<StoreCredit>);
    let confirm = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let api = StoredValue::new(api);
    let issue = href(&format!(
        "{CREDIT_PAGE}?new&customer={}",
        encode(&customer.id)
    ));
    let remove = Callback::new(move |credit: StoreCredit| {
        pending.set(Some(credit));
        confirm.set(true);
    });
    let destroy = Callback::new(move |()| {
        let Some(credit) = pending.get_untracked() else { return };
        let Some(owner) = credit.customer_id.clone() else { return };
        busy.set(true);
        let api = api.get_value();
        spawn_write(async move {
            let call = Call::new("DELETE", credit_path(&owner, &credit.id), None);
            match retries.send::<Value>(&api, call).await {
                Ok(_) => {
                    notice.try_set(Some(t("credit.deleted").into()));
                    list.restart(cursor);
                }
                Err(err) if err.status() == Some(404) => {
                    notice.try_set(Some(t("credit.deleted").into()));
                    list.restart(cursor);
                }
                Err(err) => {
                    error.try_set(Some(loyalty_error(&err, t("credit.delete_error"), &[])));
                }
            }
            busy.try_set(false);
            confirm.try_set(false);
        });
    });
    view! {
        <Card title=t("credit.record")>
            <Banner message=notice tone="success"/>
            <Banner message=error/>
            {writable.then(|| view! {
                <div class="actions">
                    <LinkButton href=issue.clone() label=t("credit.issue") outline=true/>
                </div>
            })}
            {list.view_as(Some(5), t("credit.customer_loading"), t("credit.customer_error"), move |page: Page<StoreCredit>| {
                if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                    return view! {
                        <EmptyState heading=t("credit.customer_empty") body=t("credit.customer_empty_body")/>
                    }.into_any();
                }
                view! {
                    <p class="eu-label">{items(page.data.len())}</p>
                    {credit_rows(page.data, &timezone, writable, remove)}
                    <Pager cursor=cursor next=page.meta.next_cursor/>
                }.into_any()
            })}
            {writable.then(|| view! {
                <ConfirmDialog
                    open=confirm
                    title=t("credit.delete")
                    message=t("credit.delete_confirm")
                    confirm_label=t("credit.delete")
                    dismiss_label=t("credit.keep")
                    destructive=true
                    on_confirm=destroy
                />
            })}
        </Card>
    }
}
