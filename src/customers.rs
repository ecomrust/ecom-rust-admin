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
use crate::products::{load_with, tenant};
use crate::transfers::take_flag;
use crate::ui::{
    Banner, Card, CopyButton, EmptyState, Fields, Header, LinkButton, Pager, date, error_for,
    field_errors, known_error, spawn_write,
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
        let call = self.call()?;
        if call.body == Some(json!({})) {
            return self.editing.get_value();
        }
        call.send::<Customer>(api)
            .await
            .map_err(|err| self.inputs.refuse(&err, t("customers.save_error")))
            .ok()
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

pub fn delete_error(err: &ClientError) -> String {
    known_error(
        err,
        &[("customer_has_orders", t("error.customer_has_orders"))],
        t("customers.delete_error"),
        &[],
    )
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
                let api = StoredValue::new(tenant.api.clone());
                let store = tenant.api.store_id().to_owned();
                let permissions = tenant.permissions.clone();
                let current = RwSignal::new(customer);
                let busy = RwSignal::new(false);
                let notice = RwSignal::new(created.then(|| saved(t("customers.record"))));
                let error = RwSignal::new(None::<String>);
                let confirm = RwSignal::new(false);
                let deletable = Memo::new(move |_| current.with(|c| c.can_delete(&permissions)));
                let gone = StoredValue::new(store_href(&store, "customers?deleted"));
                let on_delete = Callback::new(move |()| {
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    notice.set(None);
                    error.set(None);
                    let api = api.get_value();
                    let path = current.with_untracked(|c| customer_path(&c.id));
                    spawn_write(async move {
                        let result = Call::new("DELETE", path.clone(), None).send::<Value>(&api).await;
                        if busy.is_disposed() {
                            return;
                        }
                        match result {
                            Ok(_) => nav.with_value(|ctx| ctx.navigate(gone.get_value())),
                            Err(err) => {
                                if err.code() == "customer_has_orders" {
                                    current.update(|c| c.can_be_deleted = false);
                                }
                                if let Ok(now) = api.get::<Customer>(&path).await {
                                    current.try_set(now);
                                }
                                error.try_set(Some(delete_error(&err)));
                                busy.try_set(false);
                            }
                        }
                    });
                });
                let context = StoredValue::new(context);
                view! {
                    <header class="page-header top" id="customer-header" tabindex="-1">
                        <div class="stack tight">
                            {move || {
                                let email = current.with(|c| c.email.clone());
                                view! {
                                    <div class="order-number">
                                        <h1>{email.clone()}</h1>
                                        <CopyButton value=email label=t("customers.copy_email")/>
                                    </div>
                                }
                            }}
                        </div>
                    </header>
                    <Banner message=notice tone="success"/>
                    <Banner message=error/>
                    <Card title=t("customers.profile")>
                        {move || current.with(|c| context.with_value(|ctx| profile(c, &ctx.timezone)))}
                        <Show when=move || deletable.get()>
                            <div class="actions start divider">
                                <Button variant=ButtonVariant::Destructive disabled=busy loading=busy on_click=Callback::new(move |_| confirm.set(true))>
                                    {t("customers.delete")}
                                </Button>
                            </div>
                        </Show>
                    </Card>
                    <ConfirmDialog
                        open=confirm
                        title=t("customers.delete")
                        message=t("customers.delete_confirm")
                        confirm_label=t("customers.delete")
                        dismiss_label=t("customers.keep")
                        destructive=true
                        on_confirm=on_delete
                    />
                }
            })}
        </div>
    }
}
