//! Category and option type screens.

use crate::ui::spawn_write;
use ecom_dashboard_core::{ClientError, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde_json::{Value, json};

use crate::api::{self, Call, Category, OptionType, optional};
use crate::locale::{items, t};
use crate::products::{header_action, load_with, tenant};
use crate::ui::{
    Banner, EmptyState, Field, Fields, Header, LinkButton, Rows, error_for, field_errors,
    write_error,
};

fn failure(
    err: &ClientError,
    errors: RwSignal<Fields>,
    banner: RwSignal<Option<String>>,
    shown: &[&str],
) {
    errors.try_set(field_errors(err));
    banner.try_set(Some(write_error(err, t("common.save_error"), shown)));
}

#[derive(Clone, Copy, Default)]
pub struct CategoryForm {
    pub name: RwSignal<String>,
    pub parent: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl CategoryForm {
    pub async fn submit(self, api: &StoreClient) -> bool {
        self.errors.set(Fields::new());
        self.error.set(None);
        let body = json!({
            "name": self.name.get_untracked().trim(),
            "parent_id": optional(&self.parent.get_untracked()),
        });
        match Call::new("POST", "/categories", Some(body))
            .send::<Category>(api)
            .await
        {
            Ok(_) => {
                self.name.try_set(String::new());
                self.parent.try_set(String::new());
                true
            }
            Err(err) => {
                failure(&err, self.errors, self.error, &["name", "parent_id"]);
                false
            }
        }
    }
}

pub fn categories_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_categories");
    let list = load_with(tenant.api.clone(), |api| async move {
        api::list::<Category>(&api, "/categories").await
    });
    let location = use_location();
    let creating = Memo::new(move |_| {
        writable
            && location.search.with(|q| {
                q.trim_start_matches('?')
                    .split('&')
                    .any(|pair| pair == "new" || pair.starts_with("new="))
            })
    });
    let here = tenant.href("products/categories");
    let new_href = format!("{here}?new");
    let create = move || view! { <LinkButton href=new_href.clone() label=t("categories.create")/> };
    let shown = header_action(list, writable);
    let header = {
        let create = create.clone();
        move || (shown.get() && !creating.get()).then(create.clone())
    };
    let form = CategoryForm::default();
    let busy = RwSignal::new(false);
    let api = StoredValue::new(tenant.api.clone());
    let close = {
        let here = here.clone();
        let nav = StoredValue::new(ctx);
        move || nav.with_value(|ctx| ctx.navigate(here.clone()))
    };
    let close = StoredValue::new(close);
    let form_view = move || {
        if !creating.get() {
            return None;
        }
        let parent_error = error_for(form.errors, "parent_id");
        Some(view! {
            <form
                class="eu-card"
                aria-label=t("categories.create")
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    spawn_write(async move {
                        let saved = form.submit(&api.get_value()).await;
                        if busy.is_disposed() {
                            return;
                        }
                        busy.set(false);
                        if saved {
                            list.reload();
                            if creating.get_untracked() {
                                close.with_value(|close| close());
                            }
                        }
                    });
                }
            >
                <h2>{t("categories.create")}</h2>
                <Banner message=form.error/>
                <TextField id="category-name" label=t("categories.name") value=form.name required=true disabled=busy error=error_for(form.errors, "name")/>
                <Field id="category-parent" label=t("categories.parent") error=parent_error>
                    <select
                        class="eu-input"
                        id="category-parent"
                        disabled=move || busy.get()
                        aria-invalid=move || parent_error.with(Option::is_some).then_some("true")
                        aria-describedby=move || parent_error.with(Option::is_some).then_some("category-parent-error")
                        on:change=move |event| form.parent.set(event_target_value(&event))
                    >
                        <option value="">{t("categories.no_parent")}</option>
                        {move || {
                            let rows = list.state.get().and_then(Result::ok).unwrap_or_default();
                            rows.into_iter()
                                .map(|c| {
                                    let selected = form.parent.get_untracked() == c.id;
                                    view! { <option value=c.id selected=selected>{c.name}</option> }
                                })
                                .collect_view()
                        }}
                    </select>
                </Field>
                <div class="actions">
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| close.with_value(|close| close()))>
                        {t("common.close_form")}
                    </Button>
                    <Button submit=true loading=busy>{t("categories.create")}</Button>
                </div>
            </form>
        })
    };
    view! {
        <div class="stack page">
            <Header title=t("categories.title")>{header}</Header>
            {form_view}
            {list.view(Some(2), move |rows: Vec<Category>| {
                if rows.is_empty() {
                    let create = create.clone();
                    return view! {
                        <EmptyState heading=t("categories.empty") body=t("categories.empty_body")>
                            {move || (writable && !creating.get()).then(create.clone())}
                        </EmptyState>
                    }
                    .into_any();
                }
                let name_of = |id: &Option<String>| {
                    id.as_ref()
                        .and_then(|id| rows.iter().find(|c| &c.id == id))
                        .map(|c| c.name.clone())
                        .unwrap_or_default()
                };
                let body = rows
                    .iter()
                    .map(|c| {
                        view! {
                            <tr>
                                <td><span class="clamp">{c.name.clone()}</span></td>
                                <td><span class="clamp">{name_of(&c.parent_id)}</span></td>
                            </tr>
                        }
                    })
                    .collect_view();
                view! {
                    <p class="eu-label">{items(rows.len())}</p>
                    <Table columns=vec![t("col.name"), t("categories.parent_col")]>{body}</Table>
                }
                .into_any()
            })}
        </div>
    }
}

#[derive(Clone, Copy)]
pub struct ValueRow {
    pub key: usize,
    pub id: StoredValue<Option<String>>,
    pub label: RwSignal<String>,
}

#[derive(Clone, Copy)]
pub struct OptionForm {
    pub editing: RwSignal<Option<Option<String>>>,
    pub label: RwSignal<String>,
    pub values: RwSignal<Vec<ValueRow>>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    next: StoredValue<usize>,
    rows: Rows,
    opened: StoredValue<u32>,
}

impl OptionForm {
    pub fn new() -> Self {
        Self {
            editing: RwSignal::new(None),
            label: RwSignal::new(String::new()),
            values: RwSignal::new(Vec::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            next: StoredValue::new(0),
            rows: Rows::here(),
            opened: StoredValue::new(0),
        }
    }

    fn row(self, id: Option<String>, label: String) -> ValueRow {
        let key = self.next.get_value();
        self.next.set_value(key + 1);
        self.rows.make(|| ValueRow {
            key,
            id: StoredValue::new(id),
            label: RwSignal::new(label),
        })
    }

    pub fn open(self, kind: Option<&OptionType>) {
        self.opened.update_value(|n| *n += 1);
        self.errors.set(Fields::new());
        self.error.set(None);
        self.label
            .set(kind.map(|k| k.label.clone()).unwrap_or_default());
        let mut rows: Vec<ValueRow> = kind
            .map(|k| {
                k.values
                    .iter()
                    .map(|v| self.row(Some(v.id.clone()), v.label.clone()))
                    .collect()
            })
            .unwrap_or_default();
        if rows.is_empty() {
            rows.push(self.row(None, String::new()));
        }
        self.values.set(rows);
        self.editing.set(Some(kind.map(|k| k.id.clone())));
    }

    pub fn add_value(self) {
        let row = self.row(None, String::new());
        self.values.update(|rows| rows.push(row));
    }

    pub fn remove_value(self, key: usize) {
        self.values.update(|rows| rows.retain(|row| row.key != key));
    }

    pub fn call(self) -> Option<Call> {
        let editing = self.editing.get_untracked()?;
        let label = self.label.get_untracked().trim().to_owned();
        let values: Vec<(Option<String>, String)> = self
            .values
            .get_untracked()
            .iter()
            .map(|row| {
                (
                    row.id.get_value(),
                    row.label.get_untracked().trim().to_owned(),
                )
            })
            .filter(|(id, label)| id.is_some() || !label.is_empty())
            .collect();
        Some(match editing {
            None => Call::new(
                "POST",
                "/option_types",
                Some(
                    json!({ "label": label, "values": values.into_iter().map(|(_, l)| l).collect::<Vec<_>>() }),
                ),
            ),
            Some(id) => Call::new(
                "PATCH",
                format!("/option_types/{id}"),
                Some(json!({
                    "label": label,
                    "option_values": values
                        .into_iter()
                        .map(|(id, label)| json!({ "id": id, "label": label }))
                        .collect::<Vec<Value>>(),
                })),
            ),
        })
    }

    pub async fn submit(self, api: &StoreClient) -> bool {
        let Some(call) = self.call() else {
            return false;
        };
        self.errors.set(Fields::new());
        self.error.set(None);
        let labels: Vec<String> = self
            .values
            .get_untracked()
            .iter()
            .map(|row| row.label.get_untracked().trim().to_lowercase())
            .filter(|label| !label.is_empty())
            .collect();
        if labels
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len()
            < labels.len()
        {
            self.errors.set(Fields::from([(
                "values".into(),
                t("options.duplicate").into(),
            )]));
            return false;
        }
        let opened = self.opened.get_value();
        let result = call.send::<OptionType>(api).await;
        if self.opened.try_get_value() != Some(opened) {
            return result.is_ok();
        }
        match result {
            Ok(_) => {
                self.editing.set(None);
                true
            }
            Err(err) if err.code() == "option_value_in_use" => {
                self.errors
                    .try_set(Fields::from([("values".into(), err.to_string())]));
                self.error.try_set(Some(t("common.save_error").into()));
                false
            }
            Err(err) => {
                failure(
                    &err,
                    self.errors,
                    self.error,
                    &["label", "values", "option_values"],
                );
                false
            }
        }
    }
}

impl Default for OptionForm {
    fn default() -> Self {
        Self::new()
    }
}

pub fn options_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let list = load_with(tenant.api.clone(), |api| async move {
        api::list::<OptionType>(&api, "/option_types").await
    });
    let form = OptionForm::new();
    let busy = RwSignal::new(false);
    let open = Memo::new(move |_| form.editing.with(Option::is_some));
    let create = move || {
        view! {
            <Button disabled=busy on_click=Callback::new(move |_| form.open(None))>{t("options.create")}</Button>
        }
    };
    let shown = header_action(list, writable);
    let api = StoredValue::new(tenant.api.clone());
    let value_error = Signal::derive(move || {
        form.errors
            .with(|e| e.get("values").or_else(|| e.get("option_values")).cloned())
    });
    let heading = move || {
        if form.editing.get().flatten().is_some() {
            t("options.save")
        } else {
            t("options.create")
        }
    };
    view! {
        <div class="stack page">
            <Header title=t("options.title")>{move || (shown.get() && !open.get()).then(create)}</Header>
            <Show when=move || open.get()>
                <form
                    class="eu-card"
                    aria-label=heading
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() {
                            return;
                        }
                        busy.set(true);
                        spawn_write(async move {
                            let saved = form.submit(&api.get_value()).await;
                            if saved {
                                list.reload();
                            }
                            busy.try_set(false);
                        });
                    }
                >
                    <h2>{move || if form.editing.get().flatten().is_some() { t("options.edit") } else { t("options.create") }}</h2>
                    <Banner message=form.error/>
                    <TextField id="option-label" label=t("options.label") value=form.label required=true disabled=busy error=error_for(form.errors, "label")/>
                    <fieldset class="plain">
                        <legend class="small">{t("options.values")}</legend>
                        <For each=move || form.values.get() key=|row| row.key let(row)>
                            <div class="inline-row">
                                <TextField
                                    id=format!("value-{}", row.key)
                                    label=Signal::derive(move || {
                                        let n = form.values.with(|rows| rows.iter().position(|r| r.key == row.key).unwrap_or(0) + 1);
                                        format!("{} {n}", t("options.value"))
                                    })
                                    disabled=busy value=row.label
                                />
                                <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| form.remove_value(row.key))>
                                    {t("options.remove_value")}
                                </Button>
                            </div>
                        </For>
                        {move || value_error.get().map(|e| view! { <p class="eu-field-error" role="alert">{e}</p> })}
                        <div class="actions start">
                            <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| form.add_value())>
                                {t("options.add_value")}
                            </Button>
                        </div>
                    </fieldset>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| form.editing.set(None))>
                            {t("common.close_form")}
                        </Button>
                        <Button submit=true loading=busy>{heading}</Button>
                    </div>
                </form>
            </Show>
            {list.view(Some(3), move |rows: Vec<OptionType>| {
                if rows.is_empty() {
                    return view! {
                        <EmptyState heading=t("options.empty") body=t("options.empty_body")>
                            {move || (writable && !open.get()).then(create)}
                        </EmptyState>
                    }
                    .into_any();
                }
                let count = rows.len();
                let mut columns = vec![t("options.label"), t("options.values")];
                if writable {
                    columns.push(t("col.actions"));
                }
                let body = rows
                    .into_iter()
                    .map(|kind| {
                        let values = kind.values.iter().map(|v| v.label.as_str()).collect::<Vec<_>>().join(", ");
                        let label = kind.label.clone();
                        view! {
                            <tr>
                                <td><span class="clamp">{label.clone()}</span></td>
                                <td><span class="clamp">{values}</span></td>
                                {writable.then(|| {
                                    let kind = StoredValue::new(kind);
                                    view! {
                                        <td class="row-action" data-name=label>
                                            <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| kind.with_value(|k| form.open(Some(k))))>
                                                {t("options.edit")}
                                            </Button>
                                        </td>
                                    }
                                })}
                            </tr>
                        }
                    })
                    .collect_view();
                view! {
                    <p class="eu-label">{items(count)}</p>
                    <Table columns=columns>{body}</Table>
                }
                .into_any()
            })}
        </div>
    }
}
