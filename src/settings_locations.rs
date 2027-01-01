//! The stock location list and its create and edit form.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::api::{self, Call, Page, encode, optional, page_path};
use crate::inventory::{SEARCH, invalid, list_action, saved};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, Checkbox, Choices, EmptyState, Field, Fields, Header, LinkButton, Load,
    Pager, error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/stock-locations";
const LOCATIONS: &str = "/stock_locations";

const ADDRESS: [&str; 6] = [
    "address1",
    "address2",
    "city",
    "state_code",
    "postal_code",
    "country_code",
];
const KINDS: [&str; 3] = ["warehouse", "store", "fulfillment_center"];

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Location {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub is_default: bool,
    pub active: bool,
    pub address1: Option<String>,
    pub address2: Option<String>,
    pub city: Option<String>,
    pub state_code: Option<String>,
    pub state_name: Option<String>,
    pub postal_code: Option<String>,
    pub country_code: Option<String>,
    pub pickup_enabled: bool,
    pub pickup_instructions: Option<String>,
}

impl Location {
    fn address(&self) -> [&Option<String>; 6] {
        [
            &self.address1,
            &self.address2,
            &self.city,
            &self.state_code,
            &self.postal_code,
            &self.country_code,
        ]
    }

    /// Whether shoppers can collect orders here.
    pub fn offers_pickup(&self) -> bool {
        self.active && self.pickup_enabled
    }

    fn values(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("name".into(), json!(self.name));
        out.insert("kind".into(), json!(self.kind));
        out.insert("active".into(), json!(self.active));
        out.insert("pickup_enabled".into(), json!(self.pickup_enabled));
        out.insert(
            "pickup_instructions".into(),
            json!(self.pickup_instructions),
        );
        for (key, value) in ADDRESS.iter().zip(self.address()) {
            out.insert((*key).into(), json!(value));
        }
        out
    }
}

pub fn kind_label(kind: &str) -> String {
    match kind {
        "warehouse" => t("locations.warehouse"),
        "store" => t("locations.store"),
        "fulfillment_center" => t("locations.fulfillment_center"),
        other => return other.into(),
    }
    .into()
}

fn pickup_label(location: &Location) -> &'static str {
    if location.offers_pickup() {
        t("locations.offered")
    } else {
        t("locations.not_offered")
    }
}

pub fn can_write(permissions: &Permissions) -> bool {
    permissions.can("write_settings")
}

pub fn locations_path(search: &str, cursor: Option<&str>) -> String {
    page_path(LOCATIONS, &[(SEARCH, search)], cursor)
}

fn location_path(id: &str) -> String {
    format!("{LOCATIONS}/{}", encode(id))
}

/// Every stock location of the store.
pub async fn all_locations(api: &StoreClient) -> Result<Vec<Location>, ClientError> {
    let mut all = Vec::new();
    let mut cursor = String::new();
    loop {
        let page: Page<Location> = api.get(&format!("{LOCATIONS}?limit=100{cursor}")).await?;
        all.extend(page.data);
        match page.meta.next_cursor {
            Some(next) => cursor = format!("&cursor={}", encode(&next)),
            None => return Ok(all),
        }
    }
}

pub fn location_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("name_taken", t("error.name_taken")),
        ("default_location", t("locations.default_kept")),
        ("inactive_default_location", t("locations.default_kept")),
        ("incoming_stock", t("error.incoming_stock")),
    ];
    known_error(err, &known, banner, shown)
}

pub async fn delete(api: &StoreClient, id: &str) -> Result<(), String> {
    match Call::new("DELETE", location_path(id), None)
        .send::<Value>(api)
        .await
    {
        // An earlier delete whose answer was lost may have removed it.
        Err(err) if err.code() != "not_found" => {
            Err(location_error(&err, t("locations.delete_error"), &[]))
        }
        _ => Ok(()),
    }
}

#[derive(Clone, Copy)]
pub struct LocationForm {
    pub name: RwSignal<String>,
    pub kind: RwSignal<String>,
    pub address: [RwSignal<String>; 6],
    pub active: RwSignal<bool>,
    pub pickup: RwSignal<bool>,
    pub instructions: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    editing: StoredValue<Option<Location>>,
    base: StoredValue<Map<String, Value>>,
}

impl LocationForm {
    pub fn new(location: Option<&Location>) -> Self {
        let text = |value: Option<&String>| RwSignal::new(value.cloned().unwrap_or_default());
        Self {
            name: text(location.map(|l| &l.name)),
            kind: RwSignal::new(
                location
                    .and_then(|l| KINDS.into_iter().find(|k| *k == l.kind))
                    .unwrap_or(KINDS[0])
                    .to_owned(),
            ),
            address: match location {
                Some(l) => l.address().map(|v| text(v.as_ref())),
                None => [(); 6].map(|()| text(None)),
            },
            active: RwSignal::new(location.is_none_or(|l| l.active)),
            pickup: RwSignal::new(location.is_some_and(|l| l.pickup_enabled)),
            instructions: text(location.and_then(|l| l.pickup_instructions.as_ref())),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            editing: StoredValue::new(location.cloned()),
            base: StoredValue::new(location.map(Location::values).unwrap_or_default()),
        }
    }

    fn is_default(self) -> bool {
        self.editing
            .with_value(|l| l.as_ref().is_some_and(|l| l.is_default))
    }

    pub fn call(self) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let editing = self.editing.get_value();
        let base = self.base.get_value();
        let changed = |key: &str, value: &Value| editing.is_none() || base.get(key) != Some(value);
        let mut body = Map::new();
        let mut found = Fields::new();
        let mut put = |key: &str, value: Value| {
            if changed(key, &value) {
                body.insert(key.into(), value);
                true
            } else {
                false
            }
        };

        let name = self.name.get_untracked();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let stored = base.get("name").and_then(Value::as_str);
        // The seeded default location carries the store name, which has no length limit.
        if stored.is_none_or(|s| s.split_whitespace().collect::<Vec<_>>().join(" ") != name) {
            if name.is_empty() || name.chars().count() > 255 {
                found.insert("name".into(), t("delivery.name_invalid").into());
            }
            put("name", json!(name));
        }
        put("kind", json!(self.kind.get_untracked()));
        put(
            "active",
            json!(self.is_default() || self.active.get_untracked()),
        );
        let pickup = self.pickup.get_untracked();
        put("pickup_enabled", json!(pickup));
        if pickup {
            let text = self.instructions.get_untracked();
            let value = json!(optional(&text));
            if put("pickup_instructions", value) && text.trim().chars().count() > 2000 {
                found.insert(
                    "pickup_instructions".into(),
                    t("locations.instructions_invalid").into(),
                );
            }
        }
        for (key, input) in ADDRESS.iter().zip(self.address) {
            let typed = input.get_untracked();
            let mut value = optional(&typed).map(str::to_owned);
            if *key == "country_code" {
                value = value.map(|v| v.to_ascii_uppercase());
            }
            if !put(key, json!(value)) {
                continue;
            }
            let Some(value) = value else { continue };
            if *key == "country_code"
                && (value.len() != 2 || !value.bytes().all(|b| b.is_ascii_uppercase()))
            {
                found.insert((*key).into(), t("locations.country_invalid").into());
            } else if value.chars().count() > 255 {
                found.insert((*key).into(), t("locations.too_long").into());
            }
        }
        if invalid(self.errors, self.error, found, t("locations.save_error")) {
            return None;
        }
        Some(match editing {
            Some(location) => {
                if body.contains_key("state_code") && location.state_name.is_some() {
                    body.insert("state_name".into(), Value::Null);
                }
                Call::new("PATCH", location_path(&location.id), Some(body.into()))
            }
            None => {
                body.retain(|_, v| !v.is_null());
                Call::new("POST", LOCATIONS, Some(body.into()))
            }
        })
    }

    pub async fn submit(self, api: &StoreClient) -> Option<Location> {
        let call = self.call()?;
        if call.body == Some(json!({})) {
            return self.editing.get_value();
        }
        let err = match call.send::<Location>(api).await {
            Ok(location) => return Some(location),
            Err(err) => err,
        };
        let message = t("locations.save_error");
        if err.code() == "name_taken" {
            self.errors.try_set(Fields::from([(
                "name".into(),
                t("error.name_taken").into(),
            )]));
            self.error.try_set(Some(message.into()));
            return None;
        }
        let mut shown = vec!["name", "kind", "pickup_instructions"];
        shown.extend(ADDRESS);
        self.errors.try_set(field_errors(&err));
        self.error
            .try_set(Some(location_error(&err, message, &shown)));
        if call.method == "PATCH"
            && api::unsettled(&err)
            && let Ok(now) = api.get::<Location>(&call.path).await
            && let Some(Value::Object(sent)) = &call.body
        {
            // Only the sent fields move on, so a retry leaves others' changes alone.
            let now = now.values();
            self.base.try_update_value(|base| {
                for key in sent.keys() {
                    if let Some(value) = now.get(key) {
                        base.insert(key.clone(), value.clone());
                    }
                }
            });
        }
        None
    }

    pub fn fields(self, busy: RwSignal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        let creating = self.editing.with_value(Option::is_none);
        let default = self.is_default();
        let labels = [
            t("address.address1"),
            t("locations.address2"),
            t("address.city"),
            t("locations.state"),
            t("address.postal_code"),
            t("address.country"),
        ];
        let field = move |i: usize| {
            let key = ADDRESS[i];
            view! {
                <TextField
                    id=format!("location-{key}")
                    label=format!("{} {}", labels[i], t("payments.optional"))
                    value=self.address[i]
                    disabled=busy
                    error=err(key)
                />
            }
        };
        let address = [0, 2, 4]
            .into_iter()
            .map(|i| view! { <div class="pair">{field(i)} {field(i + 1)}</div> })
            .collect_view();
        let instructions = err("pickup_instructions");
        view! {
            <Banner message=self.error/>
            <Show when=move || creating && self.name.with(String::is_empty)>
                <p class="eu-label">{t("locations.help")}</p>
            </Show>
            <TextField id="location-name" label=t("locations.name") value=self.name disabled=busy error=err("name")/>
            <Choices
                name="location-kind"
                legend=t("locations.kind")
                value=self.kind
                choices=vec![
                    (KINDS[0].into(), t("locations.warehouse").into()),
                    (KINDS[1].into(), t("locations.store").into()),
                    (KINDS[2].into(), t("locations.fulfillment_center").into()),
                ]
                disabled=busy
                error=err("kind")
            />
            {address}
            <Checkbox
                legend=t("card.status")
                label=t("payments.active")
                value=self.active
                disabled=Signal::derive(move || default || busy.get())
            />
            {default.then(|| view! { <p class="eu-label">{t("locations.default_kept")}</p> })}
            <Checkbox legend=t("locations.pickup") label=t("locations.offer_pickup") value=self.pickup disabled=busy/>
            <Show when=move || self.pickup.get()>
                <Field id="location-instructions" label=t("locations.instructions_optional") error=instructions>
                    <textarea
                        class="eu-input"
                        id="location-instructions"
                        rows="3"
                        disabled=move || busy.get()
                        aria-invalid=move || instructions.with(Option::is_some).then_some("true")
                        aria-describedby=move || instructions.with(Option::is_some).then_some("location-instructions-error")
                        prop:value=move || self.instructions.get()
                        on:input=move |event| self.instructions.set(event_target_value(&event))
                    ></textarea>
                </Field>
            </Show>
        }
    }
}

/// The read-only values of a stock location.
pub fn location_details(location: &Location) -> impl IntoView + use<> {
    let row = |label: &'static str, value: AnyView| {
        view! { <div><dt class="eu-label">{label}</dt><dd class="breakable">{value}</dd></div> }
    };
    let address = [
        &location.address1,
        &location.address2,
        &location.city,
        &location.state_name.clone().or(location.state_code.clone()),
        &location.postal_code,
        &location.country_code,
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect::<Vec<_>>()
    .join(", ");
    let address = if address.is_empty() {
        t("options.none").into()
    } else {
        address
    };
    let instructions = location
        .pickup_instructions
        .clone()
        .filter(|_| location.pickup_enabled);
    view! {
        <dl class="totals">
            {row(t("col.name"), location.name.clone().into_any())}
            {row(t("locations.kind"), kind_label(&location.kind).into_any())}
            {row(t("address.record"), address.into_any())}
            {row(t("col.status"), view! { <Badge status=if location.active { "active" } else { "disabled" }/> }.into_any())}
            {row(t("locations.pickup"), pickup_label(location).into_any())}
            {instructions.map(|text| row(t("locations.instructions"), text.into_any()))}
        </dl>
    }
}

pub fn location_rows(rows: Vec<Location>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|location| {
            let link = href(&format!("{PAGE}?edit={}", encode(&location.id)));
            let pickup = pickup_label(&location);
            view! {
                <tr>
                    <td>
                        <span class="actions start">
                            <a class="clamp" href=link>{location.name}</a>
                            {location.is_default.then(|| view! { <span class="eu-badge">{t("address.default")}</span> })}
                            {(!location.active).then(|| view! { <Badge status="disabled"/> })}
                        </span>
                    </td>
                    <td><span class="clamp">{location.city.unwrap_or_else(|| t("options.none").into())}</span></td>
                    <td>{pickup}</td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=vec![t("col.name"), t("address.city"), t("locations.pickup")]>{body}</Table> }
}

#[derive(Clone, PartialEq)]
enum Panel {
    New,
    Edit(String),
}

#[derive(Clone, Copy)]
struct Locations {
    api: StoredValue<StoreClient>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    list: Load<Page<Location>>,
    cursor: RwSignal<Option<String>>,
    panel: Memo<Option<Panel>>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<String>>,
    writable: bool,
}

impl Locations {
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

    /// Runs one write at a time, then refreshes the list and closes the form.
    fn run(self, done: String, write: impl Future<Output = bool> + 'static) {
        if self.busy.get_untracked() || !self.writable {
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
                self.list.restart(self.cursor);
                if self.panel.get_untracked() == opened {
                    self.close();
                }
            }
        });
    }

    fn form(self, location: Option<Location>) -> AnyView {
        if !self.writable {
            let Some(location) = location else {
                return ().into_any();
            };
            return view! {
                {location_details(&location)}
                <div class="actions">{self.close_button()}</div>
            }
            .into_any();
        }
        let form = LocationForm::new(location.as_ref());
        let busy = self.busy;
        let deleting = RwSignal::new(false);
        let saving = Signal::derive(move || busy.get() && !deleting.get());
        let confirm = RwSignal::new(false);
        let delete_error = RwSignal::new(None::<String>);
        let (label, pending) = if location.is_some() {
            (t("locations.save"), t("locations.saving"))
        } else {
            (t("locations.create"), t("locations.creating"))
        };
        let removable = location.filter(|l| !l.is_default).map(|l| {
            let id = StoredValue::new(l.id);
            Callback::new(move |()| {
                if busy.get_untracked() {
                    return;
                }
                deleting.set(true);
                let (api, id) = (self.api.get_value(), id.get_value());
                self.run(t("locations.deleted").into(), async move {
                    form.error.set(None);
                    delete_error.set(None);
                    let result = delete(&api, &id).await;
                    deleting.try_set(false);
                    match result {
                        Ok(()) => true,
                        Err(message) => {
                            delete_error.try_set(Some(message));
                            false
                        }
                    }
                });
            })
        });
        view! {
            <form
                class="stack"
                aria-label=label
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    let api = self.api.get_value();
                    self.run(saved(t("locations.record")), async move {
                        delete_error.set(None);
                        form.submit(&api).await.is_some()
                    });
                }
            >
                {form.fields(busy)}
                <div class="actions">
                    {self.close_button()}
                    <Button submit=true disabled=busy loading=saving>
                        {move || if saving.get() { pending } else { label }}
                    </Button>
                </div>
            </form>
            {removable.map(|on_delete| view! {
                <div class="stack divider">
                    <Banner message=delete_error/>
                    <div>
                        <Button variant=ButtonVariant::Destructive disabled=busy loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                            {t("locations.delete")}
                        </Button>
                    </div>
                </div>
                <ConfirmDialog
                    open=confirm
                    title=t("locations.delete")
                    message=t("locations.delete_confirm")
                    confirm_label=t("locations.delete")
                    dismiss_label=t("locations.keep")
                    destructive=true
                    on_confirm=on_delete
                />
            })}
        }
        .into_any()
    }

    fn panel_view(self, panel: Panel) -> AnyView {
        match panel {
            Panel::New => {
                view! { <Card title=t("locations.create")>{self.form(None)}</Card> }.into_any()
            }
            Panel::Edit(id) => {
                let record = load_with(self.api.get_value(), move |api| {
                    let path = location_path(&id);
                    async move { api.get::<Location>(&path).await }
                });
                let title = if self.writable {
                    t("locations.edit")
                } else {
                    t("locations.record")
                };
                view! {
                    <Card title=title>
                        {record.record_as(t("locations.form_loading"), t("locations.load_error"), move |location: Location| self.form(Some(location)))}
                        <Show when=move || !record.state.with(|s| matches!(s, Some(Ok(_))))>
                            <div class="actions">{self.close_button()}</div>
                        </Show>
                    </Card>
                }
                .into_any()
            }
        }
    }
}

pub fn locations_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = can_write(&tenant.permissions);
    let query = use_query_map();
    let panel = Memo::new(move |_| {
        query.with(|q| match q.get("edit").filter(|id| !id.is_empty()) {
            Some(id) => Some(Panel::Edit(id)),
            None => (writable && q.get("new").is_some()).then_some(Panel::New),
        })
    });
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let search_error = RwSignal::new(None::<String>);
    let cursor = RwSignal::new(None::<String>);
    let filtered =
        Signal::derive(move || !search.with(String::is_empty) || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = locations_path(&search.get(), cursor.get().as_deref());
        async move { api.get::<Page<Location>>(&path).await }
    });
    let page = Locations {
        api: StoredValue::new(tenant.api.clone()),
        nav: StoredValue::new(ctx),
        store: StoredValue::new(tenant.api.store_id().to_owned()),
        list,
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
    let create = move || {
        view! { <LinkButton href=href(&format!("{PAGE}?new")) label=t("locations.create")/> }
    };
    let shown = list_action(list, writable, filtered);
    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("locations.title")>
                {move || (closed() && shown.get()).then(create)}
            </Header>
            <Banner message=page.notice tone="success"/>
            {move || panel.get().map(|panel| page.panel_view(panel))}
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
                <TextField id="search" label=t("locations.search") value=input kind="search" error=search_error/>
                <Button variant=ButtonVariant::Outline submit=true>{t("locations.search_submit")}</Button>
            </form>
            {list.view_as(Some(3), t("locations.loading"), t("locations.error"), move |rows: Page<Location>| {
                if rows.data.is_empty() && cursor.with_untracked(Option::is_none) {
                    if filtered.get_untracked() {
                        return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                    }
                    return view! {
                        <EmptyState heading=t("locations.empty") body=t("locations.empty_body")>
                            {move || (writable && closed()).then(create)}
                        </EmptyState>
                    }
                    .into_any();
                }
                view! {
                    <p class="eu-label">{items(rows.data.len())}</p>
                    {location_rows(rows.data, &href)}
                    <Pager cursor=cursor next=rows.meta.next_cursor/>
                }
                .into_any()
            })}
        </div>
    }
}
