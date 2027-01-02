//! The customer list and the customer detail page.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, MoneyText, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::{self, Call, Context, Page, encode, optional, page_path};
use crate::inventory::{SEARCH, focus_later, invalid, list_action, saved};
use crate::locale::{items, t};
use crate::loyalty::{Named, customer_credits};
use crate::orders::{Order, order_rows};
use crate::products::{load_with, tenant};
use crate::settings_imports::ListCsvActions;
use crate::transfers::take_flag;
use crate::ui::{
    Banner, Card, Checkbox, CopyButton, EmptyState, Fields, Header, LinkButton, Load, Pager, date,
    error_for, field_errors, known_error, spawn_write,
};

const CUSTOMERS: &str = "/customers";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Customer {
    pub id: String,
    pub email: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub full_name: Option<String>,
    pub phone: Option<String>,
    pub orders_count: i32,
    pub total_spent: String,
    pub currency: String,
    pub last_order_completed_at: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub can_be_deleted: bool,
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_customers")
}

impl Customer {
    pub fn can_delete(&self, permissions: &Permissions) -> bool {
        self.can_be_deleted && can_write(permissions)
    }

    fn bare(&self) -> bool {
        self.full_name.is_none() && self.phone.is_none()
    }

    fn spent(&self) -> impl IntoView + use<> {
        view! { <MoneyText amount=self.total_spent.clone() currency=self.currency.clone()/> }
    }
}

pub fn customers_path(search: &str, cursor: Option<&str>) -> String {
    page_path(CUSTOMERS, &[(SEARCH, search)], cursor)
}

/// Every customer, following the list cursor until the last page.
pub async fn all_customers(api: &StoreClient) -> Result<Vec<Customer>, ClientError> {
    let mut cursor = None;
    let mut rows = Vec::new();
    loop {
        let page = api
            .get::<crate::api::Page<Customer>>(&customers_path("", cursor.as_deref()))
            .await?;
        rows.extend(page.data);
        match page.meta.next_cursor {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => cursor = Some(next),
            _ => return Ok(rows),
        }
    }
}

pub fn customer_path(id: &str) -> String {
    format!("{CUSTOMERS}/{}", encode(id))
}

/// One text input of a customer or address form.
#[derive(Clone, Copy)]
pub struct Input {
    pub key: &'static str,
    label: &'static str,
    kind: &'static str,
    required: bool,
    pub value: RwSignal<String>,
}

impl Input {
    fn new(key: &'static str, label: &'static str, kind: &'static str, required: bool) -> Self {
        Self {
            key,
            label,
            kind,
            required,
            value: RwSignal::new(String::new()),
        }
    }

    fn read(self) -> String {
        let value = self.value.get_untracked().trim().to_owned();
        match self.key {
            "email" => value.to_ascii_lowercase(),
            "country_code" => value.to_ascii_uppercase(),
            _ => value,
        }
    }

    fn problem(self, value: &str) -> Option<&'static str> {
        if value.is_empty() {
            return self.required.then(|| t("customers.required"));
        }
        if value.chars().count() > 255 || value.chars().any(char::is_control) {
            return Some(t("customers.too_long"));
        }
        match self.key {
            "email" => {
                let shaped = value
                    .split_once('@')
                    .is_some_and(|(user, host)| !user.is_empty() && !host.is_empty());
                (!shaped || value.len() > 254 || value.contains(char::is_whitespace))
                    .then(|| t("customers.email_invalid"))
            }
            "country_code" => (value.len() != 2 || !value.bytes().all(|b| b.is_ascii_uppercase()))
                .then(|| t("taxes.country_invalid")),
            _ => None,
        }
    }

    fn view(self, prefix: &str, busy: Signal<bool>, errors: RwSignal<Fields>) -> AnyView {
        view! {
            <TextField
                id=format!("{prefix}-{}", self.key)
                label=self.label
                value=self.value
                kind=self.kind
                autocomplete="off"
                required=self.required
                disabled=busy
                error=error_for(errors, self.key)
            />
        }
        .into_any()
    }
}

/// The inputs a form sends, checked and trimmed.
#[derive(Clone, Copy)]
pub struct Inputs<const N: usize> {
    pub list: [Input; N],
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl<const N: usize> Inputs<N> {
    fn new(list: [Input; N]) -> Self {
        Self {
            list,
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn get(self, key: &str) -> RwSignal<String> {
        self.list
            .iter()
            .find(|i| i.key == key)
            .expect("a form input")
            .value
    }

    fn fill(self, stored: &[&str]) {
        for (input, value) in self.list.iter().zip(stored) {
            input.value.set((*value).to_owned());
        }
    }

    fn blank(self) -> bool {
        self.list.iter().all(|i| i.value.with(String::is_empty))
    }

    /// Every value on a create, or only the changed ones on an edit.
    fn body(self, stored: Option<&[&str]>, banner: &str) -> Option<Map<String, Value>> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let mut body = Map::new();
        for (at, input) in self.list.iter().enumerate() {
            let value = input.read();
            let changed = stored.is_none_or(|s| s[at] != value);
            // An untouched stored value is left as the kernel holds it.
            if changed && let Some(problem) = input.problem(&value) {
                found.insert(input.key.into(), problem.into());
            }
            if changed {
                body.insert(input.key.into(), json!(optional(&value)));
            }
        }
        (!invalid(self.errors, self.error, found, banner)).then_some(body)
    }

    fn refuse(self, err: &ClientError, banner: &str) {
        let mut fields = field_errors(err);
        if err.code() == "label_taken" {
            fields.insert("label".into(), t("error.label_taken").into());
        } else if fields.get("email").is_some_and(|m| m == "is already used") {
            fields.insert("email".into(), t("customers.email_taken").into());
        }
        let shown = self.list.map(|i| i.key);
        self.errors.try_set(fields);
        self.error
            .try_set(Some(known_error(err, &[], banner, &shown)));
    }

    fn pair(self, prefix: &str, busy: Signal<bool>, at: usize) -> AnyView {
        view! {
            <div class="pair">
                {self.list[at].view(prefix, busy, self.errors)}
                {self.list.get(at + 1).map(|i| i.view(prefix, busy, self.errors))}
            </div>
        }
        .into_any()
    }
}

fn text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or_default()
}

fn customer_values(c: &Customer) -> [&str; 4] {
    [
        &c.email,
        text(&c.first_name),
        text(&c.last_name),
        text(&c.phone),
    ]
}

#[derive(Clone, Copy)]
pub struct CustomerForm {
    pub inputs: Inputs<4>,
    editing: StoredValue<Option<Customer>>,
}

impl Default for CustomerForm {
    fn default() -> Self {
        Self::new(None)
    }
}

impl CustomerForm {
    pub fn new(customer: Option<&Customer>) -> Self {
        let inputs = Inputs::new([
            Input::new("email", t("auth.email"), "email", true),
            Input::new("first_name", t("customers.first_name"), "text", false),
            Input::new("last_name", t("customers.last_name"), "text", false),
            Input::new("phone", t("customers.phone_optional"), "tel", false),
        ]);
        if let Some(c) = customer {
            inputs.fill(&customer_values(c));
        }
        Self {
            inputs,
            editing: StoredValue::new(customer.cloned()),
        }
    }

    pub fn call(self) -> Option<Call> {
        let banner = t("customers.save_error");
        let Some(stored) = self.editing.get_value() else {
            let body = self.inputs.body(None, banner)?;
            return Some(Call::new("POST", CUSTOMERS, Some(Value::Object(body))));
        };
        let body = self.inputs.body(Some(&customer_values(&stored)), banner)?;
        Some(Call::new(
            "PATCH",
            customer_path(&stored.id),
            Some(Value::Object(body)),
        ))
    }

    pub async fn submit(self, api: &StoreClient) -> Option<Customer> {
        self.save(api).await.ok()
    }

    /// Saves the form. A failure whose outcome is unknown carries the reread customer.
    pub async fn save(self, api: &StoreClient) -> Result<Customer, Option<Customer>> {
        let call = self.call().ok_or(None)?;
        if call.body == Some(json!({})) {
            // A retry with nothing left to send must show the customer as the kernel holds it now.
            return api.get::<Customer>(&call.path).await.map_err(|_| None);
        }
        let err = match call.send::<Customer>(api).await {
            Ok(next) => return Ok(next),
            Err(err) => err,
        };
        self.inputs.refuse(&err, t("customers.save_error"));
        if call.method != "PATCH" || !api::unsettled(&err) {
            return Err(None);
        }
        let now = api.get::<Customer>(&call.path).await.map_err(|_| None)?;
        let sent = |key: &str| call.body.as_ref().is_some_and(|b| b.get(key).is_some());
        // Only the sent fields move on, so a retry leaves others' changes alone.
        self.editing.try_update_value(|editing| {
            if let Some(base) = editing {
                if sent("email") {
                    base.email.clone_from(&now.email);
                }
                if sent("first_name") {
                    base.first_name.clone_from(&now.first_name);
                }
                if sent("last_name") {
                    base.last_name.clone_from(&now.last_name);
                }
                if sent("phone") {
                    base.phone.clone_from(&now.phone);
                }
            }
        });
        Err(Some(now))
    }

    pub fn fields(self, busy: Signal<bool>) -> impl IntoView + use<> {
        let inputs = self.inputs;
        let email = inputs.get("email");
        let stored = self
            .editing
            .with_value(|c| c.as_ref().map(|c| c.email.clone()));
        view! {
            <Banner message=inputs.error/>
            <Show when=move || busy.get()>
                <p class="eu-label" role="status">{t("customers.form_loading")}</p>
            </Show>
            <Show when=move || inputs.blank()>
                <p class="eu-label">{t("customers.form_help")}</p>
            </Show>
            {inputs.list[0].view("customer", busy, inputs.errors)}
            {stored.map(|stored| view! {
                <Show when=move || email.with(|e| e.trim().to_ascii_lowercase() != stored)>
                    <p class="eu-label">{t("customers.email_moves")}</p>
                </Show>
            })}
            {inputs.pair("customer", busy, 1)}
            {inputs.list[3].view("customer", busy, inputs.errors)}
        }
    }
}

pub fn customer_rows(
    rows: Vec<Customer>,
    href: &dyn Fn(&str) -> String,
    timezone: &str,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|c| {
            let link = href(&format!("customers/{}", encode(&c.id)));
            let spent = c.spent();
            let created = date(&c.created_at, timezone);
            view! {
                <tr>
                    <td><a class="clamp" href=link>{c.email}</a></td>
                    <td><span class="clamp">{c.full_name.unwrap_or_else(|| t("options.none").into())}</span></td>
                    <td class="num">{c.orders_count}</td>
                    <td>{spent}</td>
                    <td><span class="eu-label">{created}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("auth.email"),
            t("col.name"),
            t("orders.title"),
            t("customers.spent"),
            t("transfer.created"),
        ]>
            {body}
        </Table>
    }
}

pub fn customers_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let query = use_query_map();
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let deleted = take_flag("deleted");
    let notice = RwSignal::new(deleted.then(|| t("customers.deleted").to_owned()));
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let search_error = RwSignal::new(None::<String>);
    let cursor = RwSignal::new(None::<String>);
    let filtered =
        Signal::derive(move || !search.with(String::is_empty) || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = customers_path(&search.get(), cursor.get().as_deref());
        async move { api.get::<Page<Customer>>(&path).await }
    });
    let context = load_with(
        tenant.api.clone(),
        |api| async move { api::context(&api).await },
    );
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let create =
        move || view! { <LinkButton href=href("customers?new") label=t("customers.create")/> };
    let shown = list_action(list, writable, filtered);
    let nav = StoredValue::new(ctx);
    let go = move |to: &str| nav.with_value(|ctx| ctx.navigate(href(to)));
    let api = StoredValue::new(tenant.api.clone());
    let busy = RwSignal::new(false);

    let form_view = move || {
        if !creating.get() {
            return None;
        }
        notice.set(None);
        let form = CustomerForm::new(None);
        focus_later("customer-email".into());
        Some(view! {
            <Card title=t("customers.create")>
                <form
                    class="stack"
                    aria-label=t("customers.create")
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
                            if let Some(customer) = created {
                                list.restart(cursor);
                                if creating.try_get_untracked() == Some(true) {
                                    go(&format!("customers/{}?created", encode(&customer.id)));
                                }
                            }
                        });
                    }
                >
                    {form.fields(busy.into())}
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| go("customers"))>
                            {t("common.close_form")}
                        </Button>
                        <Button submit=true loading=busy>
                            {move || if busy.get() { t("customers.creating") } else { t("customers.create") }}
                        </Button>
                    </div>
                </form>
            </Card>
        })
    };

    view! {
        <div class="stack page">
            <Header title=t("customers.title")>
                {move || (shown.get() && !creating.get()).then(create)}
            </Header>
            <ListCsvActions
                api=api.get_value()
                kind="customers"
                write=writable
                read=true
                href=href("settings/imports?import=new&kind=customers")
                search=search
            />
            <Banner message=notice tone="success"/>
            {form_view}
            <form
                class="search"
                role="search"
                on:submit=move |event| {
                    event.prevent_default();
                    let term = input.get_untracked().trim().to_owned();
                    if term.chars().count() > 256 || term.contains('\0') {
                        search_error.set(Some(t("customers.search_invalid").into()));
                        return;
                    }
                    search_error.set(None);
                    if term == search.get_untracked() && cursor.with_untracked(Option::is_none) {
                        list.reload();
                    } else {
                        cursor.set(None);
                        search.set(term);
                    }
                }
            >
                <TextField id="search" label=t("customers.search") value=input kind="search" error=search_error/>
                <Button variant=ButtonVariant::Outline submit=true>{t("customers.search_submit")}</Button>
            </form>
            {context.view_as(Some(5), t("customers.loading"), t("customers.error"), move |context| {
                list.view_as(Some(5), t("customers.loading"), t("customers.error"), move |page: Page<Customer>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        if filtered.get_untracked() {
                            return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                        }
                        return view! {
                            <EmptyState heading=t("customers.empty") body=t("customers.empty_body")>
                                {move || (writable && !creating.get()).then(create)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {customer_rows(page.data, &href, &context.timezone)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }
                    .into_any()
                })
            })}
        </div>
    }
}

/// The read-only profile of a customer.
pub fn profile(c: &Customer, timezone: &str) -> impl IntoView + use<> {
    let row = |label: &'static str, value: AnyView| {
        view! { <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div> }
    };
    let value = |v: &Option<String>| {
        v.clone()
            .unwrap_or_else(|| t("options.none").into())
            .into_any()
    };
    let bare = c.bare();
    view! {
        {bare.then(|| view! { <EmptyState heading=t("customers.bare") body=t("customers.bare_body")/> })}
        <dl class="totals">
            {row(t("auth.email"), c.email.clone().into_any())}
            {(!bare).then(|| view! {
                {row(t("col.name"), value(&c.full_name))}
                {row(t("customers.phone"), value(&c.phone))}
            })}
            {row(t("orders.title"), c.orders_count.into_any())}
            {row(t("customers.spent"), c.spent().into_any())}
            {c.last_order_completed_at.as_deref().map(|at| row(t("customers.last_order"), date(at, timezone).into_any()))}
            {row(t("transfer.created"), date(&c.created_at, timezone).into_any())}
        </dl>
    }
}

/// Delete customer, shown only while the customer can be deleted.
pub fn delete_action(
    customer: RwSignal<Customer>,
    permissions: std::sync::Arc<Permissions>,
    working: Signal<bool>,
    deleting: Signal<bool>,
    confirm: RwSignal<bool>,
) -> impl IntoView + use<> {
    let deletable = Memo::new(move |_| customer.with(|c| c.can_delete(&permissions)));
    view! {
        <Show when=move || deletable.get()>
            <div class="actions start divider">
                <Button variant=ButtonVariant::Destructive disabled=working loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                    {t("customers.delete")}
                </Button>
            </div>
        </Show>
    }
}

pub fn delete_error(err: &ClientError) -> String {
    known_error(
        err,
        &[("customer_has_orders", t("error.customer_has_orders"))],
        t("customers.delete_error"),
        &[],
    )
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Address {
    pub id: String,
    pub label: Option<String>,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub company: Option<String>,
    pub address1: Option<String>,
    pub address2: Option<String>,
    pub city: String,
    pub postal_code: Option<String>,
    pub country_code: String,
    pub state_code: Option<String>,
    pub state_name: Option<String>,
    pub phone: Option<String>,
    pub is_default_billing: bool,
    pub is_default_shipping: bool,
}

impl Address {
    pub fn is_default(&self) -> bool {
        self.is_default_billing && self.is_default_shipping
    }

    fn recipient(&self) -> String {
        [text(&self.first_name), text(&self.last_name)]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn title(&self) -> String {
        self.label
            .clone()
            .or_else(|| self.address1.clone())
            .unwrap_or_else(|| self.city.clone())
    }

    fn badge(&self) -> Option<&'static str> {
        match (self.is_default_shipping, self.is_default_billing) {
            (true, true) => Some(t("address.default")),
            (true, false) => Some(t("address.default_shipping")),
            (false, true) => Some(t("address.default_billing")),
            (false, false) => None,
        }
    }

    fn lines(&self) -> Vec<String> {
        let state = self.state_code.as_ref().or(self.state_name.as_ref());
        let place = [Some(&self.city), state, self.postal_code.as_ref()]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        [
            Some(self.recipient()),
            self.company.clone(),
            self.address1.clone(),
            self.address2.clone(),
            Some(place),
            Some(self.country_code.clone()),
            self.phone.clone(),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect()
    }

    /// Takes the reread values of the fields a lost write sent.
    fn advance(&mut self, now: &Address, sent: impl Fn(&str) -> bool) {
        if sent("label") {
            self.label.clone_from(&now.label);
        }
        if sent("first_name") {
            self.first_name.clone_from(&now.first_name);
        }
        if sent("last_name") {
            self.last_name.clone_from(&now.last_name);
        }
        if sent("address1") {
            self.address1.clone_from(&now.address1);
        }
        if sent("address2") {
            self.address2.clone_from(&now.address2);
        }
        if sent("city") {
            self.city.clone_from(&now.city);
        }
        if sent("postal_code") {
            self.postal_code.clone_from(&now.postal_code);
        }
        if sent("country_code") {
            self.country_code.clone_from(&now.country_code);
        }
        if sent("state_code") {
            self.state_code.clone_from(&now.state_code);
        }
        if sent("state_name") {
            self.state_name.clone_from(&now.state_name);
        }
        if sent("is_default_billing") {
            self.is_default_billing.clone_from(&now.is_default_billing);
        }
        if sent("is_default_shipping") {
            self.is_default_shipping
                .clone_from(&now.is_default_shipping);
        }
    }

    fn values(&self) -> [&str; 9] {
        [
            text(&self.label),
            text(&self.first_name),
            text(&self.last_name),
            text(&self.address1),
            text(&self.address2),
            &self.city,
            text(&self.state_code),
            text(&self.postal_code),
            &self.country_code,
        ]
    }
}

pub fn addresses_path(customer: &str) -> String {
    format!("{}/addresses", customer_path(customer))
}

pub fn address_path(customer: &str, id: &str) -> String {
    format!("{}/{}", addresses_path(customer), encode(id))
}

pub fn orders_path(customer: &str) -> String {
    format!("/orders?filter[customer_id][eq]={}", encode(customer))
}

#[derive(Clone, Copy)]
pub struct AddressForm {
    pub inputs: Inputs<9>,
    pub default: RwSignal<bool>,
    /// The kernel makes a customer's first address the default.
    first: bool,
    editing: StoredValue<Option<Address>>,
}

impl AddressForm {
    pub fn new(address: Option<&Address>, first: bool) -> Self {
        let inputs = Inputs::new([
            Input::new("label", t("address.label"), "text", false),
            Input::new("first_name", t("setup.first_name"), "text", true),
            Input::new("last_name", t("setup.last_name"), "text", true),
            Input::new("address1", t("address.address1"), "text", true),
            Input::new("address2", t("address.address2"), "text", false),
            Input::new("city", t("address.city"), "text", true),
            Input::new("state_code", t("address.state"), "text", false),
            Input::new("postal_code", t("address.postal_code"), "text", true),
            Input::new("country_code", t("address.country"), "text", true),
        ]);
        if let Some(a) = address {
            inputs.fill(&a.values());
        }
        Self {
            inputs,
            default: RwSignal::new(first || address.is_some_and(Address::is_default)),
            first,
            editing: StoredValue::new(address.cloned()),
        }
    }

    pub fn call(self, customer: &str) -> Option<Call> {
        let banner = t("address.save_error");
        let default = self.default.get_untracked();
        let stored = self.editing.get_value();
        let mut body = match &stored {
            Some(a) => self.inputs.body(Some(&a.values()), banner)?,
            None => self.inputs.body(None, banner)?,
        };
        // A create that repeats a saved address reuses it, so false would clear its default.
        if stored
            .as_ref()
            .map_or(default, |a| a.is_default() != default)
        {
            body.insert("is_default_billing".into(), json!(default));
            body.insert("is_default_shipping".into(), json!(default));
        }
        let Some(stored) = stored else {
            return Some(Call::new(
                "POST",
                addresses_path(customer),
                Some(Value::Object(body)),
            ));
        };
        // The kernel drops the stored state when the country changes.
        if body.contains_key("country_code") {
            let state = self.inputs.get("state_code").get_untracked();
            body.insert("state_code".into(), json!(optional(&state)));
        }
        if body.contains_key("state_code") && stored.state_name.is_some() {
            body.insert("state_name".into(), Value::Null);
        }
        Some(Call::new(
            "PATCH",
            address_path(customer, &stored.id),
            Some(Value::Object(body)),
        ))
    }

    pub async fn submit(
        self,
        api: &StoreClient,
        customer: &str,
    ) -> Result<bool, Option<ClientError>> {
        let call = self.call(customer).ok_or(None)?;
        if call.body == Some(json!({})) {
            return Ok(false);
        }
        let err = match call.send::<Address>(api).await {
            Ok(_) => return Ok(true),
            Err(err) => err,
        };
        self.inputs.refuse(&err, t("address.save_error"));
        if call.method == "PATCH"
            && api::unsettled(&err)
            && let Ok(now) = api.get::<Address>(&call.path).await
        {
            let sent = |key: &str| call.body.as_ref().is_some_and(|b| b.get(key).is_some());
            self.editing.try_update_value(|editing| {
                if let Some(base) = editing {
                    base.advance(&now, sent);
                }
            });
        }
        Err(Some(err))
    }

    pub fn fields(self, busy: Signal<bool>) -> impl IntoView + use<> {
        let inputs = self.inputs;
        let first = self.first;
        view! {
            <Banner message=inputs.error/>
            <Show when=move || busy.get()>
                <p class="eu-label" role="status">{t("address.form_loading")}</p>
            </Show>
            <Show when=move || inputs.blank()>
                <p class="eu-label">{t("address.form_help")}</p>
            </Show>
            {inputs.list[0].view("address", busy, inputs.errors)}
            {[1, 3, 5, 7].map(|at| inputs.pair("address", busy, at))}
            <Checkbox
                legend=t("address.defaults")
                label=t("address.make_default")
                value=self.default
                disabled=Signal::derive(move || first || busy.get())
            />
            {first.then(|| view! { <p class="eu-label">{t("address.first_default")}</p> })}
        }
    }
}

/// A saved address as text.
pub fn address_summary(a: &Address) -> impl IntoView + use<> {
    view! {
        <div class="actions start">
            <strong class="breakable">{a.title()}</strong>
            {a.badge().map(|b| view! { <span class="eu-badge" data-tone="success">{b}</span> })}
        </div>
        <div class="line">
            {a.lines().into_iter().map(|line| view! { <span>{line}</span> }).collect_view()}
        </div>
    }
}

pub fn customer_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let path = customer_path(ctx.id.as_deref().unwrap_or_default());
    let detail = load_with(tenant.api.clone(), move |api| {
        let path = path.clone();
        async move {
            let customer = api.get::<Customer>(&path).await?;
            Ok((api::context(&api).await?, customer))
        }
    });
    let created = take_flag("created");
    let back = tenant.href("customers");
    let nav = StoredValue::new(ctx);
    view! {
        <div class="stack page">
            <a href=back class="back">{t("customers.back")}</a>
            {detail.record_as(t("customers.detail_loading"), t("customers.detail_error"), move |(context, customer): (Context, Customer)| {
                let book = addresses_path(&customer.id);
                let addresses = load_with(tenant.api.clone(), move |api| {
                    let path = book.clone();
                    async move { api::list::<Address>(&api, &path).await }
                });
                let orders = tenant.permissions.can("read_orders").then(|| {
                    let path = orders_path(&customer.id);
                    load_with(tenant.api.clone(), move |api| {
                        let path = path.clone();
                        async move { api::list::<Order>(&api, &path).await }
                    })
                });
                Detail {
                    api: StoredValue::new(tenant.api.clone()),
                    store: StoredValue::new(tenant.api.store_id().to_owned()),
                    id: StoredValue::new(customer.id.clone()),
                    nav,
                    context: StoredValue::new(context),
                    customer: RwSignal::new(customer),
                    addresses,
                    orders,
                    busy: RwSignal::new(None),
                    editing: RwSignal::new(false),
                    panel: RwSignal::new(None),
                    error: RwSignal::new(None),
                    notice: RwSignal::new(created.then(|| saved(t("customers.record")))),
                    book_error: RwSignal::new(None),
                    book_notice: RwSignal::new(None),
                    writable: can_write(&tenant.permissions),
                    permissions: StoredValue::new(tenant.permissions.clone()),
                }
                .view()
            })}
        </div>
    }
}

/// The write running on the detail page.
#[derive(Debug, Clone, PartialEq)]
enum Write {
    Profile,
    Delete,
    Address,
    Remove(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Panel {
    Add,
    Edit(String),
}

#[derive(Clone, Copy)]
struct Detail {
    api: StoredValue<StoreClient>,
    store: StoredValue<String>,
    id: StoredValue<String>,
    nav: StoredValue<RouteCtx>,
    context: StoredValue<Context>,
    customer: RwSignal<Customer>,
    addresses: Load<Vec<Address>>,
    orders: Option<Load<Vec<Order>>>,
    busy: RwSignal<Option<Write>>,
    editing: RwSignal<bool>,
    panel: RwSignal<Option<Panel>>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    book_error: RwSignal<Option<String>>,
    book_notice: RwSignal<Option<String>>,
    writable: bool,
    permissions: StoredValue<std::sync::Arc<Permissions>>,
}

impl Detail {
    fn working(self) -> Signal<bool> {
        Signal::derive(move || self.busy.with(Option::is_some))
    }

    fn doing(self, write: Write) -> Signal<bool> {
        Signal::derive(move || self.busy.with(|b| b.as_ref() == Some(&write)))
    }

    fn clear(self) {
        for banner in [self.error, self.notice, self.book_error, self.book_notice] {
            banner.set(None);
        }
    }

    fn start(self, write: Write) -> Option<(StoreClient, String)> {
        if self.busy.with_untracked(Option::is_some) {
            return None;
        }
        self.busy.set(Some(write));
        self.clear();
        Some((self.api.get_value(), self.id.get_value()))
    }

    fn save(self, form: CustomerForm) {
        let Some((api, _)) = self.start(Write::Profile) else {
            return;
        };
        spawn_write(async move {
            let next = form.save(&api).await;
            if self.busy.is_disposed() {
                return;
            }
            match next {
                Ok(next) => {
                    self.customer.set(next);
                    self.editing.set(false);
                    self.notice.set(Some(saved(t("customers.record"))));
                    focus_later("customer-header".into());
                }
                Err(Some(now)) => self.customer.set(now),
                Err(None) => {}
            }
            self.busy.try_set(None);
        });
    }

    fn delete(self) {
        let Some((api, id)) = self.start(Write::Delete) else {
            return;
        };
        let gone = self
            .store
            .with_value(|s| store_href(s, "customers?deleted"));
        spawn_write(async move {
            let path = customer_path(&id);
            let result = Call::new("DELETE", path.clone(), None)
                .send::<Value>(&api)
                .await;
            if self.busy.is_disposed() {
                return;
            }
            let leave = move || {
                self.nav.try_with_value(|ctx| ctx.navigate(gone));
            };
            let Err(err) = result else {
                leave();
                return;
            };
            // A lost answer may follow a delete that went through.
            if err.code() == "not_found" {
                leave();
                return;
            }
            if err.code() == "customer_has_orders" {
                self.customer.update(|c| c.can_be_deleted = false);
                if let Some(orders) = self.orders {
                    orders.replace(api::list(&api, &orders_path(&id)).await);
                }
            }
            match api.get::<Customer>(&path).await {
                Ok(now) => {
                    self.customer.try_set(now);
                }
                Err(missing) if missing.code() == "not_found" => {
                    leave();
                    return;
                }
                Err(_) => {}
            }
            self.error.try_set(Some(delete_error(&err)));
            self.busy.try_set(None);
            focus_later("customer-header".into());
        });
    }

    async fn reread_book(self, api: &StoreClient, id: &str) {
        let book = api::list::<Address>(api, &addresses_path(id)).await;
        self.addresses.replace(book);
    }

    fn save_address(self, form: AddressForm) {
        let Some((api, id)) = self.start(Write::Address) else {
            return;
        };
        spawn_write(async move {
            let result = form.submit(&api, &id).await;
            if self.busy.is_disposed() {
                return;
            }
            match result {
                Ok(_) => {
                    self.panel.set(None);
                    self.reread_book(&api, &id).await;
                    self.book_notice.try_set(Some(saved(t("address.record"))));
                    focus_later("customer-addresses".into());
                }
                Err(Some(err)) if err.code() == "not_found" => {
                    self.panel.set(None);
                    self.reread_book(&api, &id).await;
                    self.book_error.try_set(Some(t("address.gone").into()));
                    focus_later("customer-addresses".into());
                }
                Err(Some(err)) if api::unsettled(&err) => self.reread_book(&api, &id).await,
                Err(_) => {}
            }
            self.busy.try_set(None);
        });
    }

    fn remove_address(self, address: String) {
        let Some((api, id)) = self.start(Write::Remove(address.clone())) else {
            return;
        };
        spawn_write(async move {
            let result = Call::new("DELETE", address_path(&id, &address), None)
                .send::<Value>(&api)
                .await;
            if self.busy.is_disposed() {
                return;
            }
            if result.is_ok()
                && self
                    .panel
                    .with_untracked(|p| matches!(p, Some(Panel::Edit(open)) if *open == address))
            {
                self.panel.set(None);
            }
            self.reread_book(&api, &id).await;
            match result {
                Ok(_) => self.book_notice.try_set(Some(t("address.deleted").into())),
                Err(err) => self.book_error.try_set(Some(known_error(
                    &err,
                    &[("not_found", t("address.gone"))],
                    t("address.delete_error"),
                    &[],
                ))),
            };
            self.busy.try_set(None);
            focus_later("customer-addresses".into());
        });
    }

    fn open(self, panel: Panel) {
        // An open form keeps its unsaved input until it is saved or closed.
        if self.busy.with_untracked(Option::is_some) || self.panel.with_untracked(Option::is_some) {
            return;
        }
        self.clear();
        self.panel.set(Some(panel));
    }

    fn close_panel(self) -> impl IntoView + use<> {
        view! {
            <Button
                variant=ButtonVariant::Outline
                disabled=self.working()
                on_click=Callback::new(move |_| {
                    self.panel.set(None);
                    focus_later("customer-addresses".into());
                })
            >
                {t("common.close_form")}
            </Button>
        }
    }

    fn close_edit(self) -> impl IntoView + use<> {
        view! {
            <Button
                variant=ButtonVariant::Outline
                disabled=self.working()
                on_click=Callback::new(move |_| {
                    self.editing.set(false);
                    focus_later("customer-header".into());
                })
            >
                {t("common.close_form")}
            </Button>
        }
    }

    fn editor(self) -> impl IntoView + use<> {
        let path = self.id.with_value(|id| customer_path(id));
        let fresh = load_with(self.api.get_value(), move |api| {
            let path = path.clone();
            async move { api.get::<Customer>(&path).await }
        });
        let saving = self.doing(Write::Profile);
        let working = self.working();
        view! {
            {fresh.view_as(None, t("customers.form_loading"), t("customers.detail_error"), move |now: Customer| {
                let form = CustomerForm::new(Some(&now));
                self.customer.set(now);
                focus_later("customer-email".into());
                view! {
                    <form
                        class="stack"
                        aria-label=t("customers.save")
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            self.save(form);
                        }
                    >
                        {form.fields(saving)}
                        <div class="actions">
                            {self.close_edit()}
                            <Button submit=true disabled=working loading=saving>
                                {move || if saving.get() { t("customers.saving") } else { t("customers.save") }}
                            </Button>
                        </div>
                    </form>
                }
            })}
            <Show when=move || !fresh.state.with(|s| matches!(s, Some(Ok(_))))>
                <div class="actions">{self.close_edit()}</div>
            </Show>
        }
    }

    fn address_form(self, form: AddressForm, title: &'static str) -> impl IntoView + use<> {
        let saving = self.doing(Write::Address);
        let working = self.working();
        focus_later("address-label".into());
        view! {
            <form
                class="stack"
                aria-label=title
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    self.save_address(form);
                }
            >
                <h3>{title}</h3>
                {form.fields(saving)}
                <div class="actions">
                    {self.close_panel()}
                    <Button variant=ButtonVariant::Outline submit=true disabled=working loading=saving>
                        {move || if saving.get() { t("address.saving") } else { t("address.save") }}
                    </Button>
                </div>
            </form>
        }
    }

    fn address_panel(self) -> Option<AnyView> {
        let panel = self.panel.get()?;
        Some(match panel {
            Panel::Add => {
                let first = self
                    .addresses
                    .state
                    .with_untracked(|s| matches!(s, Some(Ok(book)) if book.is_empty()));
                view! {
                    <div class="variant">
                        {self.address_form(AddressForm::new(None, first), t("address.add"))}
                    </div>
                }
                .into_any()
            }
            Panel::Edit(address) => {
                let path = self.id.with_value(|id| address_path(id, &address));
                let fresh = load_with(self.api.get_value(), move |api| {
                    let path = path.clone();
                    async move { api.get::<Address>(&path).await }
                });
                view! {
                    <div class="variant">
                        {fresh.view_as(None, t("address.form_loading"), t("address.load_error"), move |now: Address| {
                            self.address_form(AddressForm::new(Some(&now), false), t("address.edit"))
                        })}
                        <Show when=move || !fresh.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_panel()}</div>
                        </Show>
                    </div>
                }
                .into_any()
            }
        })
    }

    fn book(self) -> impl IntoView + use<> {
        let working = self.working();
        let writable = self.writable;
        let add = move || {
            (writable && self.panel.with(Option::is_none)).then(|| view! {
                <Button variant=ButtonVariant::Outline disabled=working on_click=Callback::new(move |_| self.open(Panel::Add))>
                    {t("address.add")}
                </Button>
            })
        };
        view! {
            <Card title=t("address.title")>
                <div class="stack" id="customer-addresses" tabindex="-1">
                    <Banner message=self.book_notice tone="success"/>
                    <Banner message=self.book_error/>
                    {move || self.address_panel()}
                    {self.addresses.view_as(None, t("address.loading"), t("address.error"), move |book: Vec<Address>| {
                        if book.is_empty() {
                            return view! {
                                <EmptyState heading=t("address.empty") body=t("address.empty_body")>{add}</EmptyState>
                            }
                            .into_any();
                        }
                        view! {
                            <div class="spread">
                                <p class="eu-label">{items(book.len())}</p>
                                {add}
                            </div>
                            <ul class="variant-list">
                                {book.into_iter().map(|a| {
                                    let title = a.title();
                                    let actions = writable.then(|| {
                                        let confirm = RwSignal::new(false);
                                        let removing = self.doing(Write::Remove(a.id.clone()));
                                        let id = StoredValue::new(a.id.clone());
                                        view! {
                                            <div class="actions start">
                                                <button
                                                    type="button"
                                                    class="eu-button"
                                                    data-variant="outline"
                                                    aria-label=format!("{} {title}", t("address.edit"))
                                                    disabled=move || working.get() || self.panel.with(Option::is_some)
                                                    on:click=move |_| self.open(Panel::Edit(id.get_value()))
                                                >
                                                    {t("address.edit")}
                                                </button>
                                                <button
                                                    type="button"
                                                    class="eu-button"
                                                    data-variant="destructive"
                                                    aria-label=format!("{} {title}", t("address.delete"))
                                                    aria-busy=move || removing.get().then_some("true")
                                                    disabled=move || working.get()
                                                    on:click=move |_| confirm.set(true)
                                                >
                                                    {t("address.delete")}
                                                </button>
                                            </div>
                                            <ConfirmDialog
                                                open=confirm
                                                title=t("address.delete")
                                                message=t("address.delete_confirm")
                                                confirm_label=t("address.delete")
                                                dismiss_label=t("address.keep")
                                                destructive=true
                                                on_confirm=Callback::new(move |()| self.remove_address(id.get_value()))
                                            />
                                        }
                                    });
                                    view! {
                                        <li class="variant" aria-label=title.clone()>
                                            {address_summary(&a)}
                                            {actions}
                                        </li>
                                    }
                                }).collect_view()}
                            </ul>
                        }
                        .into_any()
                    })}
                </div>
            </Card>
        }
    }

    fn view(self) -> impl IntoView + use<> {
        let working = self.working();
        let deleting = self.doing(Write::Delete);
        let confirm = RwSignal::new(false);
        let editing = self.editing;
        let open_edit = Callback::new(move |_| {
            self.clear();
            editing.set(true);
        });
        let profile_card = move || {
            if editing.get() {
                return self.editor().into_any();
            }
            view! {
                {move || self.customer.with(|c| self.context.with_value(|ctx| profile(c, &ctx.timezone)))}
                {delete_action(self.customer, self.permissions.get_value(), working, deleting, confirm)}
            }
            .into_any()
        };
        let orders = self.orders.map(|orders| view! {
            <Card title=t("orders.title")>
                {orders.view_as(Some(5), t("customers.orders_loading"), t("customers.orders_error"), move |rows: Vec<Order>| {
                    if rows.is_empty() {
                        return view! { <EmptyState heading=t("orders.empty") body=t("customers.orders_empty_body")/> }.into_any();
                    }
                    let href = move |path: &str| self.store.with_value(|s| store_href(s, path));
                    view! {
                        <p class="eu-label">{items(rows.len())}</p>
                        {self.context.with_value(|ctx| order_rows(rows, &href, ctx))}
                    }
                    .into_any()
                })}
            </Card>
        });
        view! {
            <header class="page-header top" id="customer-header" tabindex="-1">
                <div class="stack tight">
                    {move || {
                        let email = self.customer.with(|c| c.email.clone());
                        view! {
                            <div class="order-number">
                                <h1>{email.clone()}</h1>
                                <CopyButton value=email label=t("customers.copy_email")/>
                            </div>
                        }
                    }}
                </div>
                {self.writable.then(|| view! {
                    <Show when=move || !editing.get()>
                        <div class="actions">
                            <Button disabled=working on_click=open_edit>{t("customers.edit")}</Button>
                        </div>
                    </Show>
                })}
            </header>
            <Banner message=self.notice tone="success"/>
            <Banner message=self.error/>
            <Card title=t("customers.profile")>{profile_card}</Card>
            {orders}
            {self.book()}
            {self.permissions.with_value(|p| p.can("read_store_credits")).then(|| {
                let customer = self.customer.get_untracked();
                let store = self.store;
                customer_credits(
                    self.api.get_value(),
                    Named { id: customer.id, email: customer.email, full_name: customer.full_name },
                    self.permissions.get_value(),
                    self.context.with_value(|c| c.timezone.clone()),
                    move |path| store.with_value(|store| store_href(store, path)),
                )
            })}
            {self.writable.then(|| view! {
                <ConfirmDialog
                    open=confirm
                    title=t("customers.delete")
                    message=t("customers.delete_confirm")
                    confirm_label=t("customers.delete")
                    dismiss_label=t("customers.keep")
                    destructive=true
                    on_confirm=Callback::new(move |()| self.delete())
                />
            })}
        }
    }
}
