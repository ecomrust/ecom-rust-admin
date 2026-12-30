//! CSV import and export for products and customers.

use ecom_dashboard_core::{
    ClientError, Download, Permissions, RouteCtx, StoreClient, new_idempotency_key,
};
use ecom_ui::{Button, ButtonVariant, Table};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{Call, Page, Retries, encode, page_path};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Badge, Banner, Card, EmptyState, Field, Fields, Header, LinkButton, Load, Pager, Rows, Select,
    error_for, field_errors, known_error, spawn_write,
};

pub const PAGE: &str = "settings/imports";
const IMPORTS: &str = "/imports";
const EXPORTS: &str = "/exports";
/// The largest CSV the kernel accepts, matching its 100 MiB upload cap.
pub const CSV_MAX_BYTES: u64 = 100 * 1024 * 1024;
const POLL_MS: u64 = 2_000;
/// Five minutes of two-second polls.
const EXPORT_POLLS: u32 = 150;

const KNOWN: [(&str, &str); 2] = [
    ("invalid_csv", "error.invalid_csv"),
    ("import_in_progress", "error.import_in_progress"),
];

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SchemaField {
    pub name: String,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Mapping {
    pub schema_field: String,
    pub file_column: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Import {
    pub id: String,
    pub number: String,
    pub kind: String,
    pub status: String,
    pub original_filename: Option<String>,
    pub rows_count: i32,
    pub completed_rows_count: i32,
    pub failed_rows_count: i32,
    pub error_message: Option<String>,
    #[serde(default)]
    pub schema_fields: Vec<SchemaField>,
    #[serde(default)]
    pub csv_headers: Vec<String>,
    #[serde(default)]
    pub sample_row: Value,
    #[serde(default)]
    pub mappings: Vec<Mapping>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ImportRow {
    pub row_number: i32,
    pub status: String,
    #[serde(default)]
    pub errors: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Export {
    pub id: String,
    pub number: String,
    pub kind: String,
    pub status: String,
    pub filename: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Uploaded {
    id: String,
}

impl Import {
    pub fn mapping(&self) -> bool {
        self.status == "mapping"
    }

    pub fn running(&self) -> bool {
        matches!(self.status.as_str(), "completed_mapping" | "processing")
    }

    pub fn finished(&self) -> bool {
        matches!(self.status.as_str(), "completed" | "failed")
    }

    pub fn processed(&self) -> i32 {
        self.completed_rows_count + self.failed_rows_count
    }
}

impl Export {
    pub fn running(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "processing")
    }
}

pub fn write_key(kind: &str) -> &'static str {
    if kind == "customers" {
        "write_customers"
    } else {
        "write_products"
    }
}

pub fn read_key(kind: &str) -> &'static str {
    if kind == "customers" {
        "read_customers"
    } else {
        "read_products"
    }
}

pub fn kinds(permissions: &Permissions, write: bool) -> Vec<&'static str> {
    ["products", "customers"]
        .into_iter()
        .filter(|kind| {
            permissions.can(if write {
                write_key(kind)
            } else {
                read_key(kind)
            })
        })
        .collect()
}

pub fn kind_label(kind: &str) -> String {
    match kind {
        "customers" => t("imports.customers"),
        _ => t("imports.products"),
    }
    .into()
}

pub fn status_label(status: &str) -> String {
    match status {
        "mapping" => t("imports.mapping"),
        "completed_mapping" | "pending" => t("imports.queued"),
        "processing" => t("imports.processing"),
        "completed" => t("imports.completed"),
        "failed" => t("imports.failed"),
        other => return other.into(),
    }
    .into()
}

/// Why this file cannot be uploaded, without reading its contents.
pub fn file_refusal(name: &str, size: u64) -> Option<&'static str> {
    if size == 0 {
        Some(t("imports.empty_file"))
    } else if size > CSV_MAX_BYTES {
        Some(t("imports.too_large"))
    } else if !name.to_ascii_lowercase().ends_with(".csv") {
        Some(t("imports.not_csv"))
    } else {
        None
    }
}

pub fn progress(import: &Import) -> String {
    t("imports.progress")
        .replace("{done}", &import.processed().to_string())
        .replace("{total}", &import.rows_count.to_string())
        .replace("{failed}", &import.failed_rows_count.to_string())
}

/// Whether every required field is mapped and no column is used twice.
pub fn mapping_ready(import: &Import, chosen: &[(String, String)]) -> bool {
    let mut used = Vec::new();
    for field in &import.schema_fields {
        let column = chosen
            .iter()
            .find(|(name, _)| name == &field.name)
            .map(|(_, column)| column.as_str())
            .unwrap_or("");
        if field.required && column.is_empty() {
            return false;
        }
        if !column.is_empty() {
            if used.contains(&column) {
                return false;
            }
            used.push(column);
        }
    }
    true
}

pub fn mapping_body(chosen: &[(String, String)]) -> Value {
    json!({
        "mappings": chosen
            .iter()
            .map(|(field, column)| {
                json!({
                    "schema_field": field,
                    "file_column": if column.is_empty() { Value::Null } else { json!(column) },
                })
            })
            .collect::<Vec<_>>(),
    })
}

pub fn export_call(kind: &str, search: &str) -> Call {
    let search = search.trim();
    let filters = if search.is_empty() {
        json!([])
    } else {
        json!([{ "field": "search", "op": "contains", "value": search }])
    };
    Call::new(
        "POST",
        EXPORTS,
        Some(json!({ "kind": kind, "filters": filters })),
    )
}

pub fn imports_path(cursor: Option<&str>) -> String {
    page_path(IMPORTS, &[], cursor)
}

pub fn exports_path(cursor: Option<&str>) -> String {
    page_path(EXPORTS, &[], cursor)
}

pub fn rows_path(id: &str, failed: bool, cursor: Option<&str>) -> String {
    page_path(
        &format!("{IMPORTS}/{}/rows", encode(id)),
        &[("filter[status][eq]", if failed { "failed" } else { "" })],
        cursor,
    )
}

fn csv_error(err: &ClientError, banner: &str) -> String {
    let known: Vec<(&str, &str)> = KNOWN.iter().map(|(code, key)| (*code, t(key))).collect();
    known_error(err, &known, banner, &["file", "kind", "mappings"])
}

async fn pause(ms: u64) {
    use std::cell::RefCell;
    use std::rc::Rc;
    let state = Rc::new(RefCell::new((false, None::<std::task::Waker>)));
    let timer = state.clone();
    set_timeout(
        move || {
            let mut timer = timer.borrow_mut();
            timer.0 = true;
            if let Some(waker) = timer.1.take() {
                waker.wake();
            }
        },
        std::time::Duration::from_millis(ms),
    );
    std::future::poll_fn(|cx| {
        let mut state = state.borrow_mut();
        if state.0 {
            std::task::Poll::Ready(())
        } else {
            state.1 = Some(cx.waker().clone());
            std::task::Poll::Pending
        }
    })
    .await
}

fn open_url(url: &str) {
    let _ = window().location().set_href(url);
}

pub async fn download_link(api: &StoreClient, path: &str) -> Result<Download, ClientError> {
    api.download(path).await
}

pub async fn open_download(api: &StoreClient, path: &str) -> Result<(), ClientError> {
    let link = download_link(api, path).await?;
    open_url(&link.url);
    Ok(())
}

/// One Idempotency-Key for the chosen CSV. A different name or bytes mints a new key.
pub fn held_upload_key(
    held: &mut Option<(String, Vec<u8>, String)>,
    filename: &str,
    bytes: &[u8],
) -> String {
    if let Some((name, held_bytes, key)) = held.as_ref()
        && name == filename
        && held_bytes.as_slice() == bytes
    {
        return key.clone();
    }
    let key = new_idempotency_key();
    *held = Some((filename.to_owned(), bytes.to_vec(), key.clone()));
    key
}

/// Uploads one CSV and opens the import that waits for mapping.
/// A newly chosen file replaces any held upload. The held id is reused only
/// when the file input is empty.
pub async fn start_import(
    api: &StoreClient,
    retries: Retries,
    kind: &str,
    filename: &str,
    content_type: &str,
    bytes: &[u8],
    held: Option<String>,
    key: &str,
) -> Result<(Import, String), (ClientError, Option<String>)> {
    let file_id = if !filename.is_empty() {
        let kind_type = if content_type.is_empty() {
            "text/csv"
        } else {
            content_type
        };
        match api
            .upload_to_with_key::<Uploaded>("/imports/upload", filename, kind_type, bytes, key)
            .await
        {
            Ok(file) => file.id,
            Err(err) => return Err((err, None)),
        }
    } else if let Some(id) = held {
        id
    } else {
        return Err((ClientError::Decode("csv file is required".into()), None));
    };
    let call = Call::new(
        "POST",
        IMPORTS,
        Some(json!({ "kind": kind, "file_id": file_id })),
    );
    match retries.send::<Import>(api, call).await {
        Ok(import) => Ok((import, file_id)),
        Err(err) => Err((err, Some(file_id))),
    }
}

pub async fn complete_mapping(
    api: &StoreClient,
    retries: Retries,
    id: &str,
    chosen: &[(String, String)],
) -> Result<Import, ClientError> {
    retries
        .send(
            api,
            Call::new(
                "POST",
                format!("{IMPORTS}/{}/complete_mapping", encode(id)),
                Some(mapping_body(chosen)),
            ),
        )
        .await
}

pub async fn retry_failed(
    api: &StoreClient,
    retries: Retries,
    id: &str,
) -> Result<Import, ClientError> {
    retries
        .send(
            api,
            Call::new(
                "POST",
                format!("{IMPORTS}/{}/retry_failed_rows", encode(id)),
                None,
            ),
        )
        .await
}

pub async fn start_export(
    api: &StoreClient,
    retries: Retries,
    kind: &str,
    search: &str,
) -> Result<Export, ClientError> {
    retries.send(api, export_call(kind, search)).await
}

/// Polls an export until it finishes or the five-minute wait ends.
pub async fn follow_export(api: &StoreClient, id: &str) -> Result<(Export, bool), ClientError> {
    for _ in 0..EXPORT_POLLS {
        let export: Export = api.get(&format!("{EXPORTS}/{}", encode(id))).await?;
        if !export.running() {
            return Ok((export, false));
        }
        pause(POLL_MS).await;
    }
    let export: Export = api.get(&format!("{EXPORTS}/{}", encode(id))).await?;
    let long = export.running();
    Ok((export, long))
}

/// Outline Import CSV and Export CSV for a product or customer list.
#[component]
pub fn ListCsvActions(
    api: StoreClient,
    kind: &'static str,
    write: bool,
    read: bool,
    href: String,
    #[prop(into)] search: Signal<String>,
) -> impl IntoView {
    view! {
        {write.then(|| view! { <LinkButton href=href.clone() outline=true label=t("imports.import")/> })}
        {read.then(|| view! { <ExportBar api=api.clone() kind=kind search=search/> })}
    }
}

/// Starts an export of the current list filter and offers the file when it is ready.
#[component]
pub fn ExportBar(
    api: StoreClient,
    kind: &'static str,
    #[prop(into)] search: Signal<String>,
) -> impl IntoView {
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<String>);
    let ready = RwSignal::new(None::<String>);
    let retries = Retries::new();
    let api = StoredValue::new(api);
    let start = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        notice.set(Some(t("imports.preparing").into()));
        ready.set(None);
        let search = search.get_untracked();
        let api = api.get_value();
        spawn_write(async move {
            match start_export(&api, retries, kind, &search).await {
                Ok(export) => match follow_export(&api, &export.id).await {
                    Ok((done, long)) => {
                        busy.try_set(false);
                        if long {
                            notice.try_set(Some(t("imports.export_long").into()));
                        } else if done.status == "completed" {
                            notice.try_set(None);
                            ready.try_set(Some(done.id));
                        } else {
                            notice.try_set(None);
                            error.try_set(Some(
                                done.error_message
                                    .unwrap_or_else(|| t("imports.export_error").into()),
                            ));
                        }
                    }
                    Err(err) => {
                        busy.try_set(false);
                        notice.try_set(None);
                        error.try_set(Some(csv_error(&err, t("imports.export_error"))));
                    }
                },
                Err(err) => {
                    busy.try_set(false);
                    notice.try_set(None);
                    error.try_set(Some(csv_error(&err, t("imports.export_error"))));
                }
            }
        });
    };
    let download = move |_| {
        let Some(id) = ready.get_untracked() else {
            return;
        };
        let api = api.get_value();
        spawn_write(async move {
            if let Err(err) = open_download(&api, &format!("{EXPORTS}/{}", encode(&id))).await {
                error.try_set(Some(csv_error(&err, t("imports.export_error"))));
            }
        });
    };
    view! {
        <span class="actions start">
            <Button variant=ButtonVariant::Outline disabled=busy loading=busy on_click=Callback::new(start)>
                {move || if busy.get() { t("imports.preparing") } else { t("imports.export") }}
            </Button>
            {move || {
                ready.get().is_some().then(|| {
                    view! {
                        <Button variant=ButtonVariant::Outline on_click=Callback::new(download)>
                            {t("imports.download")}
                        </Button>
                    }
                })
            }}
        </span>
        <Banner message=notice/>
        <Banner message=error tone="danger"/>
    }
}

pub fn imports_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let query = use_query_map();
    let panel = Memo::new(move |_| query.with(|q| q.get("import")));
    let kind_query = Memo::new(move |_| query.with(|q| q.get("kind")));
    let export_query = Memo::new(move |_| query.with(|q| q.get("export")));
    let readable = !kinds(&tenant.permissions, false).is_empty();
    let import_cursor = RwSignal::new(None::<String>);
    let export_cursor = RwSignal::new(None::<String>);
    let imports = load_with(tenant.api.clone(), move |api| {
        let path = imports_path(import_cursor.get().as_deref());
        async move { api.get::<Page<Import>>(&path).await }
    });
    let exports = readable.then(|| {
        load_with(tenant.api.clone(), move |api| {
            let path = exports_path(export_cursor.get().as_deref());
            async move { api.get::<Page<Export>>(&path).await }
        })
    });
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| ecom_dashboard_core::store_href(s, path));
    let new_href = StoredValue::new(href(&format!("{PAGE}?import=new")));
    let listing =
        Memo::new(move |_| panel.with(Option::is_none) && export_query.with(Option::is_none));
    let create =
        move || view! { <LinkButton href=new_href.get_value() label=t("imports.import")/> };
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let go = move |to: &str| nav.with_value(|ctx| ctx.navigate(href(to)));
    let retries = Retries::new();
    let permissions = StoredValue::new(tenant.permissions.clone());
    let readable_kinds = kinds(&tenant.permissions, false);

    view! {
        <div class="stack page">
            <a href=href("settings") class="back">{t("settings.back")}</a>
            <Header title=t("imports.title")>
                {{
                    let create = create.clone();
                    move || {
                        (listing.get()
                            && imports.state.with(|state| match state {
                                Some(Ok(page)) => !page.data.is_empty(),
                                Some(Err(_)) => true,
                                None => false,
                            }))
                        .then(create.clone())
                    }
                }}
            </Header>
            {move || match panel.get() {
                Some(id) if id == "new" => upload_panel(
                    api.get_value(),
                    retries,
                    (*permissions.get_value()).clone(),
                    kind_query.get(),
                    go,
                )
                .into_any(),
                Some(id) => import_detail(api.get_value(), retries, id, go).into_any(),
                None => match export_query.get() {
                    Some(id) => export_detail(api.get_value(), id, go).into_any(),
                    None => {
                        let create = create.clone();
                        view! {
                        {imports.view_as(Some(4), t("imports.loading"), t("imports.error"), move |page: Page<Import>| {
                            let create = create.clone();
                            if page.data.is_empty() && import_cursor.with_untracked(Option::is_none) {
                                return view! {
                                    <EmptyState heading=t("imports.empty") body=t("imports.empty_body")>
                                        {create}
                                    </EmptyState>
                                }
                                .into_any();
                            }
                            view! {
                                <p class="eu-label">{items(page.data.len())}</p>
                                {import_rows(page.data, &href)}
                                <Pager cursor=import_cursor next=page.meta.next_cursor/>
                            }
                            .into_any()
                        })}
                        {exports.map(|exports| view! {
                            <Card title=t("imports.exports")>
                                {exports.view_as(Some(4), t("imports.exports_loading"), t("imports.exports_error"), move |page: Page<Export>| {
                                    if page.data.is_empty() && export_cursor.with_untracked(Option::is_none) {
                                        return view! {
                                            <EmptyState heading=t("imports.exports_empty") body=t("imports.exports_empty_body")/>
                                        }
                                        .into_any();
                                    }
                                    view! {
                                        <p class="eu-label">{items(page.data.len())}</p>
                                        {export_rows(page.data, &href)}
                                        <Pager cursor=export_cursor next=page.meta.next_cursor/>
                                    }
                                    .into_any()
                                })}
                            </Card>
                        })}
                        {readable.then(|| export_form(api.get_value(), retries, readable_kinds.clone(), go))}
                        }
                        .into_any()
                    },
                },
            }}
        </div>
    }
}

fn import_rows(rows: Vec<Import>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|import| {
            let link = href(&format!("{PAGE}?import={}", encode(&import.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{import.number}</a></td>
                    <td>{kind_label(&import.kind)}</td>
                    <td><Badge status=status_label(&import.status)/></td>
                    <td>
                        <span class="eu-label">
                            {import.original_filename.unwrap_or_else(|| t("options.none").into())}
                        </span>
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("imports.number"), t("imports.kind"), t("col.status"), t("imports.file")]>
            {body}
        </Table>
    }
}

fn export_rows(rows: Vec<Export>, href: &dyn Fn(&str) -> String) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|export| {
            let link = href(&format!("{PAGE}?export={}", encode(&export.id)));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{export.number}</a></td>
                    <td>{kind_label(&export.kind)}</td>
                    <td><Badge status=status_label(&export.status)/></td>
                    <td>
                        <span class="eu-label">
                            {export.filename.unwrap_or_else(|| t("options.none").into())}
                        </span>
                    </td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("imports.number"), t("imports.kind"), t("col.status"), t("imports.file")]>
            {body}
        </Table>
    }
}

fn upload_panel(
    api: StoreClient,
    retries: Retries,
    permissions: Permissions,
    preset: Option<String>,
    go: impl Fn(&str) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let allowed = kinds(&permissions, true);
    let initial = preset
        .filter(|kind| allowed.iter().any(|allowed| *allowed == kind))
        .or_else(|| allowed.first().map(|kind| (*kind).to_string()))
        .unwrap_or_default();
    let kind = RwSignal::new(initial);
    let busy = RwSignal::new(false);
    let errors = RwSignal::new(Fields::new());
    let error = RwSignal::new(None::<String>);
    let held = StoredValue::new(None::<String>);
    let upload_key = StoredValue::new(None::<(String, Vec<u8>, String)>);
    let input = NodeRef::<leptos::html::Input>::new();
    let options = Signal::derive({
        let allowed = allowed.clone();
        move || {
            allowed
                .iter()
                .map(|kind| ((*kind).to_string(), kind_label(kind)))
                .collect::<Vec<_>>()
        }
    });
    let api = StoredValue::new(api);
    let template = move |_| {
        let kind = kind.get_untracked();
        if kind.is_empty() {
            return;
        }
        let api = api.get_value();
        spawn_write(async move {
            if let Err(err) =
                open_download(&api, &format!("{IMPORTS}/template?kind={}", encode(&kind))).await
            {
                error.try_set(Some(csv_error(&err, t("imports.upload_error"))));
            }
        });
    };
    view! {
        <Card title=t("imports.import")>
            <p class="muted">{t("imports.upload_help")}</p>
            <form
                class="stack"
                aria-label=t("imports.import")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    errors.set(Fields::new());
                    error.set(None);
                    let kind_now = kind.get_untracked();
                    let mut found = Fields::new();
                    if kind_now.is_empty() {
                        found.insert("kind".into(), t("imports.choose_kind").into());
                    }
                    let file = input
                        .get_untracked()
                        .and_then(|i| i.files())
                        .and_then(|f| f.get(0));
                    match &file {
                        Some(file) => {
                            if let Some(refusal) = file_refusal(&file.name(), file.size() as u64) {
                                found.insert("file".into(), refusal.into());
                            }
                        }
                        None if held.get_value().is_none() => {
                            found.insert("file".into(), t("imports.choose_file").into());
                        }
                        None => {}
                    }
                    if !found.is_empty() {
                        errors.set(found);
                        error.set(None);
                        return;
                    }
                    busy.set(true);
                    let api = api.get_value();
                    spawn_write(async move {
                        let (filename, content_type, bytes) = if let Some(file) = file {
                            let Ok(buffer) =
                                wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await
                            else {
                                busy.try_set(false);
                                errors.try_set(Fields::from([(
                                    "file".into(),
                                    t("imports.unreadable").into(),
                                )]));
                                error.try_set(None);
                                return;
                            };
                            held.try_set_value(None);
                            (
                                file.name(),
                                file.type_(),
                                web_sys::js_sys::Uint8Array::new(&buffer).to_vec(),
                            )
                        } else {
                            (String::new(), String::new(), Vec::new())
                        };
                        let key = if filename.is_empty() {
                            String::new()
                        } else {
                            let mut key = String::new();
                            upload_key.update_value(|held_key| {
                                key = held_upload_key(held_key, &filename, &bytes);
                            });
                            key
                        };
                        match start_import(
                            &api,
                            retries,
                            &kind_now,
                            &filename,
                            &content_type,
                            &bytes,
                            held.get_value(),
                            &key,
                        )
                        .await
                        {
                            Ok((import, _)) => {
                                busy.try_set(false);
                                go(&format!("{PAGE}?import={}", encode(&import.id)));
                            }
                            Err((err, file_id)) => {
                                busy.try_set(false);
                                held.try_set_value(file_id);
                                let mut fields = field_errors(&err);
                                if err.status() == Some(413) || err.code() == "request_too_large" {
                                    fields.insert("file".into(), t("imports.too_large").into());
                                } else if err.code() == "invalid_csv" {
                                    fields.insert("file".into(), t("error.invalid_csv").into());
                                }
                                errors.try_set(fields);
                                error.try_set(Some(csv_error(&err, t("imports.upload_error"))));
                            }
                        }
                    });
                }
            >
                <Select
                    id="import-kind"
                    label=t("imports.kind")
                    value=kind
                    options=options
                    blank=t("imports.choose_kind")
                    error=error_for(errors, "kind")
                />
                <Field id="import-file" label=t("imports.file") error=error_for(errors, "file")>
                    <input
                        class="eu-input"
                        id="import-file"
                        type="file"
                        accept=".csv,text/csv"
                        node_ref=input
                        aria-invalid=move || errors.with(|e| e.contains_key("file")).then_some("true")
                    />
                </Field>
                <div class="actions">
                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| go(PAGE))>
                        {t("common.close_form")}
                    </Button>
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(template)>
                        {t("imports.template")}
                    </Button>
                    <Button submit=true loading=busy>
                        {move || if busy.get() { t("imports.uploading") } else { t("imports.upload") }}
                    </Button>
                </div>
            </form>
            <Banner message=error tone="danger"/>
        </Card>
    }
}

fn import_detail(
    api: StoreClient,
    retries: Retries,
    id: String,
    go: impl Fn(&str) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = StoredValue::new(id);
    let api_store = StoredValue::new(api.clone());
    let detail = load_with(api.clone(), {
        let id = id.get_value();
        move |api| {
            let id = id.clone();
            async move {
                api.get::<Import>(&format!("{IMPORTS}/{}", encode(&id)))
                    .await
            }
        }
    });
    let row_cursor = RwSignal::new(None::<String>);
    let failed_only = RwSignal::new(false);
    let rows = Load::<Page<ImportRow>>::idle();
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let chosen = RwSignal::new(Vec::<(String, RwSignal<String>)>::new());
    let tick = RwSignal::new(0u32);
    let polling = StoredValue::new(false);
    let owners = Rows::here();

    Effect::new(move |_| {
        tick.get();
        failed_only.track();
        row_cursor.track();
        let Some(Ok(import)) = detail.state.get() else {
            return;
        };
        if import.mapping() && chosen.with(Vec::is_empty) {
            chosen.set(
                import
                    .schema_fields
                    .iter()
                    .map(|field| {
                        let value = import
                            .mappings
                            .iter()
                            .find(|m| m.schema_field == field.name)
                            .and_then(|m| m.file_column.clone())
                            .unwrap_or_default();
                        (field.name.clone(), owners.make(|| RwSignal::new(value)))
                    })
                    .collect(),
            );
        }
        if import.running() && !polling.get_value() {
            polling.set_value(true);
            let api = api_store.get_value();
            let id = id.get_value();
            spawn_write(async move {
                loop {
                    pause(POLL_MS).await;
                    match api
                        .get::<Import>(&format!("{IMPORTS}/{}", encode(&id)))
                        .await
                    {
                        Ok(next) => {
                            let running = next.running();
                            detail.replace(Ok(next));
                            if !running {
                                break;
                            }
                        }
                        Err(_) => {}
                    }
                }
                polling.try_set_value(false);
            });
        }
        if import.finished() {
            let api = api_store.get_value();
            let id = id.get_value();
            let failed = failed_only.get();
            let cursor = row_cursor.get();
            spawn_write(async move {
                rows.start(async move {
                    api.get::<Page<ImportRow>>(&rows_path(&id, failed, cursor.as_deref()))
                        .await
                })
                .await;
            });
        }
    });

    view! {
        {detail.record_as(t("imports.detail_loading"), t("imports.detail_error"), move |import: Import| {
            if import.mapping() {
                if chosen.with(|rows| rows.len() != import.schema_fields.len()) {
                    return view! {
                        <div class="stack tight" role="status" aria-busy="true" aria-label=t("imports.mapping_loading")>
                            <p class="eu-label">{t("imports.mapping_loading")}</p>
                        </div>
                    }
                    .into_any();
                }
                return mapping_form(
                    api_store.get_value(),
                    retries,
                    import,
                    chosen,
                    busy,
                    error,
                    detail,
                    tick,
                    go,
                )
                .into_any();
            }
            let progress_text = progress(&import);
            let failed_count = import.failed_rows_count;
            let import_id = import.id.clone();
            let kind = import.kind.clone();
            let another = ecom_dashboard_core::store_href(
                api_store.get_value().store_id(),
                &format!("{PAGE}?import=new&kind={}", encode(&kind)),
            );
            view! {
                <Card title=t("imports.title")>
                    <p>
                        {import.number.clone()} " · " {kind_label(&import.kind)} " · "
                        <Badge status=status_label(&import.status)/>
                    </p>
                    {import.running().then(|| view! {
                        <p role="status">{progress_text.clone()}</p>
                    })}
                    {(import.status == "failed").then(|| view! {
                        <p class="muted">
                            {import.error_message.clone().unwrap_or_else(|| t("imports.detail_error").into())}
                        </p>
                        <LinkButton href=another.clone() outline=true label=t("imports.another")/>
                    })}
                    {import.finished().then(|| view! {
                        <div class="actions start">
                            <Button
                                variant=ButtonVariant::Outline
                                on_click=Callback::new(move |_| {
                                    failed_only.set(false);
                                    row_cursor.set(None);
                                })
                            >
                                {t("imports.all_rows")}
                            </Button>
                            <Button
                                variant=ButtonVariant::Outline
                                on_click=Callback::new(move |_| {
                                    failed_only.set(true);
                                    row_cursor.set(None);
                                })
                            >
                                {t("imports.failed_rows")}
                            </Button>
                            {(failed_count > 0 && import.status == "completed").then(|| view! {
                                <Button
                                    variant=ButtonVariant::Outline
                                    disabled=busy
                                    loading=busy
                                    on_click=Callback::new({
                                        let import_id = import_id.clone();
                                        move |_| {
                                            if busy.get_untracked() {
                                                return;
                                            }
                                            busy.set(true);
                                            error.set(None);
                                            let api = api_store.get_value();
                                            let id = import_id.clone();
                                            spawn_write(async move {
                                                match retry_failed(&api, retries, &id).await {
                                                    Ok(next) => {
                                                        busy.try_set(false);
                                                        detail.replace(Ok(next));
                                                        tick.try_update(|n| *n += 1);
                                                    }
                                                    Err(err) => {
                                                        busy.try_set(false);
                                                        error.try_set(Some(csv_error(
                                                            &err,
                                                            t("imports.retry_error"),
                                                        )));
                                                    }
                                                }
                                            });
                                        }
                                    })
                                >
                                    {t("imports.retry")}
                                </Button>
                            })}
                        </div>
                        {rows.view_as(Some(3), t("imports.rows_loading"), t("imports.rows_error"), move |page: Page<ImportRow>| {
                            if page.data.is_empty() {
                                let heading = if failed_only.get_untracked() {
                                    t("imports.rows_empty")
                                } else {
                                    t("imports.detail_empty")
                                };
                                let body = if failed_only.get_untracked() {
                                    t("imports.rows_empty_body")
                                } else {
                                    t("imports.detail_empty_body")
                                };
                                return view! { <EmptyState heading=heading body=body/> }.into_any();
                            }
                            view! {
                                {row_table(page.data)}
                                <Pager cursor=row_cursor next=page.meta.next_cursor/>
                            }
                            .into_any()
                        })}
                    })}
                    <Banner message=error tone="danger"/>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| go(PAGE))>
                            {t("imports.back")}
                        </Button>
                    </div>
                </Card>
            }
            .into_any()
        })}
    }
}

fn mapping_form(
    api: StoreClient,
    retries: Retries,
    import: Import,
    chosen: RwSignal<Vec<(String, RwSignal<String>)>>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    detail: Load<Import>,
    tick: RwSignal<u32>,
    go: impl Fn(&str) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let headers = import.csv_headers.clone();
    let sample = StoredValue::new(import.sample_row.clone());
    let fields = import.schema_fields.clone();
    let id = import.id.clone();
    let check = import.clone();
    let ready = Signal::derive(move || {
        mapping_ready(
            &check,
            &chosen
                .get()
                .into_iter()
                .map(|(name, value)| (name, value.get()))
                .collect::<Vec<_>>(),
        )
    });
    let api = StoredValue::new(api);
    view! {
        <Card title=t("imports.mapping_title")>
            <p class="muted">{t("imports.mapping_help")}</p>
            <form
                class="stack"
                aria-label=t("imports.mapping_title")
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() || !ready.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    error.set(None);
                    let mapped: Vec<(String, String)> = chosen
                        .get_untracked()
                        .into_iter()
                        .map(|(name, value)| (name, value.get_untracked()))
                        .collect();
                    let api = api.get_value();
                    let id = id.clone();
                    spawn_write(async move {
                        match complete_mapping(&api, retries, &id, &mapped).await {
                            Ok(next) => {
                                busy.try_set(false);
                                detail.replace(Ok(next));
                                tick.try_update(|n| *n += 1);
                            }
                            Err(err) => {
                                busy.try_set(false);
                                error.try_set(Some(csv_error(&err, t("imports.mapping_error"))));
                            }
                        }
                    });
                }
            >
                {fields
                    .into_iter()
                    .map(|field| {
                        let name = field.name.clone();
                        let label = if field.required {
                            field.name.clone()
                        } else {
                            format!("{} ({})", field.name, t("imports.optional"))
                        };
                        let value = chosen
                            .get_untracked()
                            .into_iter()
                            .find(|(n, _)| n == &name)
                            .map(|(_, v)| v)
                            .expect("mapping selects are prepared before the form renders");
                        let headers = headers.clone();
                        view! {
                            <div class="line">
                                <Field id=format!("map-{name}") label=label>
                                    <select
                                        class="eu-input"
                                        id=format!("map-{name}")
                                        on:change=move |event| value.set(event_target_value(&event))
                                    >
                                        <option value="" prop:selected=move || value.with(String::is_empty)>
                                            {t("imports.unmapped")}
                                        </option>
                                        {headers
                                            .into_iter()
                                            .map(|header| {
                                                let own = header.clone();
                                                view! {
                                                    <option value=header.clone() prop:selected=move || value.with(|v| *v == own)>
                                                        {header.clone()}
                                                    </option>
                                                }
                                            })
                                            .collect_view()}
                                    </select>
                                </Field>
                                <span class="eu-label wrap">
                                    {move || {
                                        let column = value.get();
                                        sample.with_value(|row| {
                                            row.get(&column)
                                                .and_then(Value::as_str)
                                                .unwrap_or("")
                                                .to_string()
                                        })
                                    }}
                                </span>
                            </div>
                        }
                    })
                    .collect_view()}
                <div class="actions">
                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| go(PAGE))>
                        {t("common.close_form")}
                    </Button>
                    <Button submit=true disabled=Signal::derive(move || busy.get() || !ready.get()) loading=busy>
                        {move || if busy.get() { t("imports.starting") } else { t("imports.start") }}
                    </Button>
                </div>
            </form>
            <Banner message=error tone="danger"/>
        </Card>
    }
}

pub fn row_error(errors: Option<&Value>) -> String {
    let Some(errors) = errors else {
        return String::new();
    };
    let message = errors
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let field = errors
        .get("field")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match (field.is_empty(), message.is_empty()) {
        (true, true) => String::new(),
        (true, false) => message.to_owned(),
        (false, true) => field.to_owned(),
        (false, false) => format!("{field} {message}"),
    }
}

fn row_table(rows: Vec<ImportRow>) -> impl IntoView {
    let body = rows
        .into_iter()
        .map(|row| {
            let error = row_error(row.errors.as_ref());
            view! {
                <tr>
                    <td class="num">{row.row_number}</td>
                    <td><Badge status=status_label(&row.status)/></td>
                    <td class="wrap">{if error.is_empty() { t("options.none").to_owned() } else { error }}</td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![t("imports.row"), t("col.status"), t("imports.row_error")]>{body}</Table>
    }
}

fn export_form(
    api: StoreClient,
    retries: Retries,
    kinds: Vec<&'static str>,
    go: impl Fn(&str) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let kind = RwSignal::new(kinds.first().copied().unwrap_or("products").to_string());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let options = Signal::derive({
        let kinds = kinds.clone();
        move || {
            kinds
                .iter()
                .map(|kind| ((*kind).to_string(), kind_label(kind)))
                .collect::<Vec<_>>()
        }
    });
    let api = StoredValue::new(api);
    view! {
        <Card title=t("imports.export")>
            <p class="muted">{t("imports.export_help")}</p>
            <form
                class="stack"
                aria-label=t("imports.export")
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    error.set(None);
                    let kind = kind.get_untracked();
                    let api = api.get_value();
                    spawn_write(async move {
                        match start_export(&api, retries, &kind, "").await {
                            Ok(export) => {
                                busy.try_set(false);
                                go(&format!("{PAGE}?export={}", encode(&export.id)));
                            }
                            Err(err) => {
                                busy.try_set(false);
                                error.try_set(Some(csv_error(&err, t("imports.export_error"))));
                            }
                        }
                    });
                }
            >
                <Select
                    id="export-kind"
                    label=t("imports.kind")
                    value=kind
                    options=options
                    blank=t("imports.choose_kind")
                />
                <div class="actions">
                    <Button variant=ButtonVariant::Outline submit=true loading=busy>
                        {move || if busy.get() { t("imports.preparing") } else { t("imports.export") }}
                    </Button>
                </div>
            </form>
            <Banner message=error tone="danger"/>
        </Card>
    }
}

fn export_detail(
    api: StoreClient,
    id: String,
    go: impl Fn(&str) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = StoredValue::new(id);
    let api_store = StoredValue::new(api.clone());
    let detail = load_with(api, {
        let id = id.get_value();
        move |api| {
            let id = id.clone();
            async move {
                api.get::<Export>(&format!("{EXPORTS}/{}", encode(&id)))
                    .await
            }
        }
    });
    let long = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let polling = StoredValue::new(false);
    Effect::new(move |_| {
        let Some(Ok(export)) = detail.state.get() else {
            return;
        };
        if export.running() && !long.get_untracked() && !polling.get_value() {
            polling.set_value(true);
            let api = api_store.get_value();
            let id = id.get_value();
            spawn_write(async move {
                let mut polls = 0u32;
                loop {
                    if polls >= EXPORT_POLLS {
                        long.try_set(true);
                        break;
                    }
                    pause(POLL_MS).await;
                    polls += 1;
                    if let Ok(next) = api
                        .get::<Export>(&format!("{EXPORTS}/{}", encode(&id)))
                        .await
                    {
                        let running = next.running();
                        detail.replace(Ok(next));
                        if !running {
                            break;
                        }
                    }
                }
                polling.try_set_value(false);
            });
        }
    });
    view! {
        {detail.record_as(t("imports.exports_loading"), t("imports.exports_error"), move |export: Export| {
            let ready = export.status == "completed";
            let export_id = export.id.clone();
            view! {
                <Card title=t("imports.exports")>
                    <p>
                        {export.number.clone()} " · " {kind_label(&export.kind)} " · "
                        <Badge status=status_label(&export.status)/>
                    </p>
                    {export.running().then(|| view! { <p role="status">{t("imports.preparing")}</p> })}
                    {move || long.get().then(|| view! { <p role="status">{t("imports.export_long")}</p> })}
                    {(export.status == "failed").then(|| view! {
                        <p class="muted">
                            {export.error_message.clone().unwrap_or_else(|| t("imports.export_error").into())}
                        </p>
                    })}
                    {ready.then(|| view! {
                        <Button
                            variant=ButtonVariant::Outline
                            on_click=Callback::new({
                                let export_id = export_id.clone();
                                move |_| {
                                    let api = api_store.get_value();
                                    let id = export_id.clone();
                                    spawn_write(async move {
                                        if let Err(err) =
                                            open_download(&api, &format!("{EXPORTS}/{}", encode(&id))).await
                                        {
                                            error.try_set(Some(csv_error(&err, t("imports.export_error"))));
                                        }
                                    });
                                }
                            })
                        >
                            {t("imports.download")}
                        </Button>
                    })}
                    <Banner message=error tone="danger"/>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| go(PAGE))>
                            {t("imports.back")}
                        </Button>
                    </div>
                </Card>
            }
        })}
    }
}
