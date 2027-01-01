use crate::ui::spawn_write;
use ecom_dashboard_core::{
    ClientError, Permissions, RouteCtx, StoreClient, Visibility, new_idempotency_key,
};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, TextField};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, Category, OptionType, Product, encode, optional, unsettled};
use crate::inventory::{invalid, whole};
use crate::locale::t;
use crate::product_form::{
    MediaForm, ProductForm, VariantForm, available, combination_count, needs_confirmation,
    picks_for, picks_text, stock_count,
};
use crate::products::{load_with, tenant};
use crate::settings_taxes::{self, TaxCategory};
use crate::ui::{
    Badge, Banner, Card, Copyable, EmptyState, Field, Fields, Load, Select, error_for,
    field_errors, known_error, write_error,
};

const SHOWN: [&str; 10] = [
    "name",
    "slug",
    "description",
    "category_ids",
    "tax_category_id",
    "delivery_profile_id",
    "sku",
    "price",
    "stock",
    "alt",
];

pub fn editor_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let id = ctx.id.clone();
    let permissions = tenant.permissions.clone();
    let read_categories = permissions.can("read_categories");
    let data = load_with(tenant.api.clone(), move |api| {
        let id = id.clone();
        async move {
            let context = api::context(&api).await?;
            let product = match id {
                Some(id) => Some(api.get::<Product>(&format!("/products/{id}")).await?),
                None => None,
            };
            let options = api::list(&api, "/option_types").await?;
            let categories = if read_categories {
                Some(api::list(&api, "/categories").await?)
            } else {
                None
            };
            Ok((product, context.default_currency, options, categories))
        }
    });
    let nav = StoredValue::new(ctx);
    let api = tenant.api.clone();
    let store = tenant.api.store_id().to_owned();
    data.view(
        None,
        move |(product, currency, options, categories): (
            Option<Product>,
            String,
            Vec<OptionType>,
            Option<Vec<Category>>,
        )| {
            let editor = Editor {
                form: ProductForm::new(product, currency, options),
                api: StoredValue::new(api.clone()),
                nav,
                store: StoredValue::new(store.clone()),
                busy: RwSignal::new(false),
                error: RwSignal::new(None),
                notice: RwSignal::new(None),
                partial: RwSignal::new(false),
                writable: permissions.can("write_products"),
            };
            editor.view(categories, &permissions)
        },
    )
}

#[derive(Clone, Copy)]
struct Editor {
    form: ProductForm,
    api: StoredValue<StoreClient>,
    nav: StoredValue<RouteCtx>,
    store: StoredValue<String>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    partial: RwSignal<bool>,
    writable: bool,
}

impl Editor {
    fn href(self, path: &str) -> String {
        ecom_dashboard_core::store_href(&self.store.get_value(), path)
    }

    fn go(self, path: &str) {
        let href = self.href(path);
        self.nav.with_value(|ctx| ctx.navigate(href));
    }

    fn report(self, failure: Option<ClientError>) {
        let partial = self.nav.with_value(|ctx| ctx.id.is_none()) && self.form.id().is_some();
        self.partial.set(partial);
        let message = match failure {
            Some(err) => write_error(&err, t("product.save_error"), &SHOWN),
            None => t("product.save_error").into(),
        };
        self.error.try_set(Some(message));
        #[cfg(target_arch = "wasm32")]
        window().scroll_to_with_x_and_y(0.0, 0.0);
    }

    /// Runs one write at a time.
    fn run<Fut>(self, done: &'static str, action: impl FnOnce(ProductForm, StoreClient) -> Fut)
    where
        Fut: Future<Output = Result<(), Option<ClientError>>> + 'static,
    {
        if self.busy.get_untracked() || !self.writable {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.partial.set(false);
        self.notice.set(None);
        let pending = action(self.form, self.api.get_value());
        spawn_write(async move {
            let result = pending.await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(()) => self.notice.set(Some(done.into())),
                Err(failure) => self.report(failure),
            }
        });
    }

    fn save(self) {
        self.run(t("product.saved"), move |form, api| async move {
            let id = form.save(&api).await?;
            if self.nav.try_with_value(|ctx| ctx.id.is_none()) == Some(true) {
                self.go(&format!("products/{id}"));
            }
            Ok(())
        });
    }

    fn status(self, action: &'static str) {
        self.run(t("product.status_changed"), move |form, api| async move {
            form.transition(&api, action).await?;
            if self.nav.try_with_value(|ctx| ctx.id.is_none()) == Some(true)
                && let Some(id) = form.id()
            {
                self.go(&format!("products/{id}"));
            }
            Ok(())
        });
    }

    fn delete(self) {
        let Some(id) = self.form.id() else { return };
        self.run(t("product.deleted"), move |_, api| async move {
            Call::new("DELETE", format!("/products/{id}"), None)
                .send::<Value>(&api)
                .await?;
            if self.nav.try_get_value().is_some() {
                self.go("products");
            }
            Ok(())
        });
    }

    fn view(
        self,
        categories: Option<Vec<Category>>,
        permissions: &Permissions,
    ) -> impl IntoView + use<> {
        let form = self.form;
        let off = !self.writable;
        let err = move |key: &'static str| error_for(form.errors, key);
        let description_error = err("description");
        let title = move || {
            form.saved.with(|p| {
                p.as_ref()
                    .map_or_else(|| t("products.create").to_owned(), |p| p.name.clone())
            })
        };
        let existing = Memo::new(move |_| form.saved.with(Option::is_some));
        let stock = permissions.can("read_stock");
        let upload = self.writable && permissions.can("write_media");
        let options = {
            let permissions = permissions.clone();
            load_with(self.api.get_value(), move |api| {
                let permissions = permissions.clone();
                async move { delivery_options(&api, &permissions).await }
            })
        };
        let digital = Memo::new(move |_| {
            options.state.with(|o| match o {
                Some(Ok(o)) => form.delivery_profile.with(|id| o.digital(id)),
                _ => false,
            })
        });
        let assets = Assets::new(self, digital);
        view! {
            <div class="stack page">
                <a href=self.href("products") class="back">{t("product.back")}</a>
                <header class="page-header">
                    <h1>{title}</h1>
                    <div class="actions">
                        {self.writable.then(|| view! {
                            <Button loading=self.busy on_click=Callback::new(move |_| self.save())>
                                {t("product.save")}
                            </Button>
                        })}
                    </div>
                </header>
                <Banner message=self.error/>
                {move || {
                    let id = self.partial.get().then(|| form.id()).flatten()?;
                    Some(view! {
                        <p class="banner" role="status">
                            {t("product.partial")} " "
                            <a href=self.href(&format!("products/{id}"))>{t("product.open_saved")}</a>
                        </p>
                    })
                }}
                <Banner message=self.notice tone="success"/>
                <fieldset class="plain editor" disabled=move || self.busy.get()>
                    <div class="stack">
                        {crate::plugin_ui::product_panels(self.api.get_value())}
                        <Card title=t("card.general")>
                            <TextField id="name" label=t("product.name") value=form.name required=true disabled=off error=err("name")/>
                            <Field id="description" label=t("product.description") error=description_error>
                                <textarea
                                    class="eu-input"
                                    id="description"
                                    rows="5"
                                    disabled=off
                                    aria-invalid=move || description_error.with(Option::is_some).then_some("true")
                                    aria-describedby=move || description_error.with(Option::is_some).then_some("description-error")
                                    prop:value=move || form.description.get()
                                    on:input=move |event| form.description.set(event_target_value(&event))
                                ></textarea>
                            </Field>
                            <TextField id="slug" label=t("product.slug") value=form.slug disabled=off error=err("slug")/>
                            <Show when=move || !existing.get()>
                                <p class="eu-label">{t("product.slug_help")}</p>
                            </Show>
                        </Card>
                        <Card title=t("card.media")>{self.media(existing, upload)}</Card>
                        <Card title=t("card.variants")>{self.variants()}</Card>
                        <Card title=t("card.prices")>
                            <For each=move || form.variants.get() key=|row| row.key let(row)>
                                <div class="variant-field">
                                    {self.row_name(&row)}
                                    <TextField
                                        id=format!("price-{}", row.key)
                                        label=format!("{} ({})", t("product.price"), form.currency.get_value())
                                        value=row.price
                                        disabled=off
                                        error=error_for(row.errors, "price")
                                    />
                                    <Show when=move || row.price.with(|p| p.trim().is_empty())>
                                        <span class="eu-badge">{t("product.unavailable")}</span>
                                    </Show>
                                </div>
                            </For>
                        </Card>
                        <Card title=t("card.stock")>
                            <p class="eu-label">{t("product.stock_help")}</p>
                            <For each=move || form.variants.get() key=|row| row.key let(row)>
                                <div class="variant-field">
                                    {self.row_name(&row)}
                                    <TextField
                                        id=format!("stock-{}", row.key)
                                        label=t("product.stock")
                                        value=row.stock
                                        kind="number"
                                        disabled=off
                                        error=error_for(row.errors, "stock")
                                    />
                                    <Show when=move || !digital.get() && row.stock.with(|s| stock_count(s).unwrap_or(0) == 0)>
                                        <span class="eu-badge">{t("product.out_of_stock")}</span>
                                    </Show>
                                    {{
                                        let saved = row.saved;
                                        move || available(saved).map(|n| view! {
                                            <span class="eu-label">{t("product.available")} ": " {n}</span>
                                        })
                                    }}
                                </div>
                            </For>
                            {stock.then(|| view! {
                                <a href=self.href("inventory") class="back">{t("product.manage_stock")}</a>
                            })}
                        </Card>
                        <Card title=t("card.tax")>
                            {options.view_as(None, t("product.tax_loading"), t("product.tax_error"), move |o: DeliveryOptions| {
                                let current = form.tax_category.get_untracked();
                                let profile_error = err("delivery_profile_id");
                                let offered = o.download.is_some();
                                let o = StoredValue::new(o);
                                let taxes = o.with_value(|o| o.taxes.clone()).map(|rows| {
                                    let options: Vec<_> = rows
                                        .into_iter()
                                        .filter(|c| !c.is_default || c.id == current)
                                        .map(|c| (c.id, c.name))
                                        .collect();
                                    view! {
                                        <Select
                                            id="tax-category"
                                            label=t("taxes.category_record")
                                            value=form.tax_category
                                            options=options
                                            blank=t("taxes.default_category")
                                            disabled=off
                                            error=err("tax_category_id")
                                        />
                                    }
                                });
                                view! {
                                    <Show when=move || form.tax_category.with(String::is_empty) && !digital.get()>
                                        <p class="eu-label">{t("product.tax_help")}</p>
                                    </Show>
                                    <div class="pair">
                                        {taxes}
                                        <Field id="delivery-profile" label=t("delivery.title") error=profile_error>
                                            <select
                                                class="eu-input"
                                                id="delivery-profile"
                                                disabled=off
                                                aria-invalid=move || profile_error.with(Option::is_some).then_some("true")
                                                aria-describedby=move || profile_error.with(Option::is_some).then_some("delivery-profile-error")
                                                on:change=move |event| {
                                                    let wanted = event_target_value(&event) == "digital";
                                                    let next = o.with_value(|o| form.saved.with_untracked(|p| {
                                                        o.choose(wanted, p.as_ref().and_then(|p| p.delivery_profile_id.as_deref()))
                                                    }));
                                                    form.delivery_profile.set(next);
                                                }
                                            >
                                                <option value="shipping" prop:selected=move || !digital.get()>{t("product.physical")}</option>
                                                {offered.then(|| view! {
                                                    <option value="digital" prop:selected=move || digital.get()>{t("product.digital")}</option>
                                                })}
                                            </select>
                                        </Field>
                                    </div>
                                    <Show when=move || digital.get()>
                                        <p class="eu-label">{t("delivery.digital_note")}</p>
                                    </Show>
                                }
                            })}
                        </Card>
                        <Show when=move || digital.get()>
                            <Card title=t("digital.title")>{assets.view(existing, upload)}</Card>
                        </Show>
                    </div>
                    <div class="stack">
                        <Card title=t("card.status")>{self.status_card(existing)}</Card>
                        {categories.map(|categories| view! {
                            <Card title=t("card.organization")>{self.categories(categories)}</Card>
                        })}
                    </div>
                </fieldset>
            </div>
        }
    }

    fn row_name(self, row: &VariantForm) -> impl IntoView + use<> {
        let picks = row.picks;
        let key = row.key;
        let form = self.form;
        view! {
            <strong class="row-name">
                {move || {
                    let text = form.option_types.with_value(|types| picks.with(|p| picks_text(types, p)));
                    if !text.is_empty() {
                        return text;
                    }
                    let index = form.variants.with(|rows| rows.iter().position(|r| r.key == key).unwrap_or(0));
                    if index == 0 {
                        t("product.default_variant").to_owned()
                    } else {
                        format!("{} {}", t("product.variant"), index + 1)
                    }
                }}
            </strong>
        }
    }

    fn status_card(self, existing: Memo<bool>) -> impl IntoView {
        let form = self.form;
        let status = Memo::new(move |_| form.status());
        let confirm_delete = RwSignal::new(false);
        view! {
            <p>{move || view! { <Badge status=status.get()/> }}</p>
            {self.writable.then(|| view! {
                <div class="actions start">
                    <Show when=move || { status.get() != "active" }>
                        <Button
                            disabled=Signal::derive(move || self.busy.get() || !form.can_activate())
                            on_click=Callback::new(move |_| self.status("activate"))
                        >
                            {t("product.activate")}
                        </Button>
                    </Show>
                    <Show when=move || { existing.get() && status.get() != "draft" }>
                        <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.status("draft"))>
                            {t("product.draft")}
                        </Button>
                    </Show>
                    <Show when=move || { existing.get() && status.get() != "archived" }>
                        <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.status("archive"))>
                            {t("product.archive")}
                        </Button>
                    </Show>
                </div>
            })}
            <p class="eu-label">{t("product.activate_help")}</p>
            <Show when=move || self.writable && existing.get()>
                <div class="divider">
                    <Button
                        variant=ButtonVariant::Destructive
                        disabled=self.busy
                        on_click=Callback::new(move |_| confirm_delete.set(true))
                    >
                        {t("product.delete")}
                    </Button>
                </div>
            </Show>
            <ConfirmDialog
                open=confirm_delete
                title=t("product.delete")
                message=t("product.delete_confirm")
                confirm_label=t("product.delete")
                dismiss_label=t("product.keep")
                destructive=true
                on_confirm=Callback::new(move |()| self.delete())
            />
        }
    }

    fn categories(self, categories: Vec<Category>) -> impl IntoView {
        let chosen = self.form.category_ids;
        let off = !self.writable;
        let error = error_for(self.form.errors, "category_ids");
        if categories.is_empty() {
            return view! {
                <p class="muted">{t("categories.empty")}</p>
                <a href=self.href("products/categories")>{t("categories.title")}</a>
            }
            .into_any();
        }
        view! {
            <fieldset class="plain">
                <legend class="small">{t("categories.title")}</legend>
                {categories
                    .into_iter()
                    .map(|category| {
                        let id = StoredValue::new(category.id);
                        view! {
                            <label class="check">
                                <input
                                    type="checkbox"
                                    disabled=off
                                    prop:checked=move || chosen.with(|c| id.with_value(|id| c.contains(id)))
                                    on:change=move |event| {
                                        let id = id.get_value();
                                        chosen.update(|c| {
                                            c.retain(|x| x != &id);
                                            if event_target_checked(&event) {
                                                c.push(id);
                                            }
                                        });
                                    }
                                />
                                <span>{category.name}</span>
                            </label>
                        }
                    })
                    .collect_view()}
            </fieldset>
            {move || error.get().map(|e| view! { <p class="eu-field-error" role="alert">{e}</p> })}
        }
        .into_any()
    }

    fn media(self, existing: Memo<bool>, upload: bool) -> impl IntoView {
        let form = self.form;
        let alt = RwSignal::new(String::new());
        let errors = RwSignal::new(Fields::new());
        let input = NodeRef::<leptos::html::Input>::new();
        let send = Callback::new(move |_| {
            let Some(file) = input
                .get_untracked()
                .and_then(|i| i.files())
                .and_then(|f| f.get(0))
            else {
                errors.set(Fields::from([("file".into(), t("media.choose").into())]));
                return;
            };
            if file.size() > 5.0 * 1024.0 * 1024.0 {
                errors.set(Fields::from([("file".into(), t("media.too_large").into())]));
                return;
            }
            errors.set(Fields::new());
            let text = alt.get_untracked();
            self.run(t("media.added"), move |form, api| async move {
                let target = form.upload_target(&text)?;
                let buffer = wasm_bindgen_futures::JsFuture::from(file.array_buffer())
                    .await
                    .map_err(|_| Some(ClientError::Network(t("media.unreadable").into())))?;
                let bytes = web_sys::js_sys::Uint8Array::new(&buffer).to_vec();
                form.attach(&api, target, &file.name(), &file.type_(), &bytes)
                    .await
                    .map_err(|err| {
                        let mut fields = field_errors(&err);
                        if err.status() == Some(413) {
                            fields.insert("file".into(), t("media.too_large").into());
                        } else if err.status() == Some(422) && fields.is_empty() {
                            fields.insert("file".into(), t("media.invalid").into());
                        }
                        errors.try_set(fields);
                        Some(err)
                    })?;
                alt.try_set(String::new());
                if let Some(input) = input.try_get_untracked().flatten() {
                    input.set_value("");
                }
                Ok(())
            });
        });
        let file_error = error_for(errors, "file");
        view! {
            <Show when=move || form.media.with(Vec::is_empty)>
                <div class="placeholder">
                    <span>{move || form.name.get()}</span>
                </div>
            </Show>
            <ul class="media-list">
                <For each=move || form.media.get() key=|row| row.media.id.clone() let(row)>
                    {self.media_row(row)}
                </For>
            </ul>
            {upload.then(|| view! {
                <Show
                    when=move || existing.get()
                    fallback=|| view! { <p class="eu-label">{t("media.after_save")}</p> }
                >
                    <Field id="media-file" label=t("media.file") error=file_error>
                        <input
                            class="eu-input"
                            id="media-file"
                            type="file"
                            accept="image/png,image/jpeg,image/gif,image/webp"
                            node_ref=input
                            aria-invalid=move || file_error.with(Option::is_some).then_some("true")
                            aria-describedby=move || file_error.with(Option::is_some).then_some("media-file-error")
                        />
                    </Field>
                    <TextField id="media-alt" label=t("media.new_alt") value=alt error=error_for(errors, "alt")/>
                    <div class="actions start">
                        <Button variant=ButtonVariant::Outline disabled=self.busy on_click=send>
                            {t("media.upload")}
                        </Button>
                    </div>
                </Show>
            })}
        }
    }

    fn media_row(self, row: MediaForm) -> impl IntoView {
        let id = StoredValue::new(row.media.id.clone());
        let saved_alt = row.saved_alt;
        let form = self.form;
        view! {
            <li class="media">
                <img
                    src=row.media.original_url.clone()
                    alt=move || {
                        let alt = saved_alt.get();
                        if alt.is_empty() { form.name.get() } else { alt }
                    }
                    loading="lazy"
                />
                <div class="stack">
                    <TextField
                        id=format!("alt-{}", row.media.id)
                        label=t("media.alt")
                        value=row.alt
                        disabled=!self.writable
                        error=error_for(row.errors, "alt")
                    />
                    {self.writable.then(|| view! {
                        <div class="actions start">
                            <Button
                                variant=ButtonVariant::Outline
                                disabled=self.busy
                                on_click=Callback::new(move |_| {
                                    self.run(t("media.removed"), move |form, api| async move {
                                        form.remove_media(&api, &id.get_value()).await?;
                                        Ok(())
                                    });
                                })
                            >
                                {t("media.remove")}
                            </Button>
                        </div>
                    })}
                </div>
            </li>
        }
    }

    fn variants(self) -> impl IntoView {
        let form = self.form;
        let types = form.option_types.get_value();
        view! {
            {self.writable.then(|| self.builder(types.clone()))}
            <ul class="variant-list">
                <For each=move || form.variants.get() key=|row| row.key children=move |row| self.variant_row(row, &types)/>
            </ul>
            {self.writable.then(|| view! {
                <div class="actions start">
                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| { form.add_variant(); })>
                        {t("product.add_variant")}
                    </Button>
                </div>
            })}
        }
    }

    fn builder(self, types: Vec<OptionType>) -> AnyView {
        let form = self.form;
        if types.is_empty() {
            return view! {
                <p class="muted">
                    {t("options.empty")} ". " <a href=self.href("products/options")>{t("options.open")}</a>
                </p>
            }
            .into_any();
        }
        let selection = RwSignal::new(
            types
                .iter()
                .map(|k| {
                    (
                        k.id.clone(),
                        k.values.iter().map(|v| v.id.clone()).collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>(),
        );
        let active = move || {
            form.offered.with(|offered| {
                selection.with(|all| {
                    offered
                        .iter()
                        .filter_map(|id| all.iter().find(|(k, _)| k == id).cloned())
                        .collect::<Vec<_>>()
                })
            })
        };
        let count = Memo::new(move |_| combination_count(&active()));
        let confirm = RwSignal::new(false);
        let generate = Callback::new(move |()| form.generate(&active()));
        view! {
            <fieldset class="plain">
                <legend class="small">{t("options.builder")}</legend>
                <div class="checks">
                    {types
                        .iter()
                        .map(|kind| {
                            let id = StoredValue::new(kind.id.clone());
                            view! {
                                <label class="check">
                                    <input
                                        type="checkbox"
                                        prop:checked=move || form.offered.with(|o| id.with_value(|id| o.contains(id)))
                                        on:change=move |event| form.offer(&id.get_value(), event_target_checked(&event))
                                    />
                                    <span>{kind.label.clone()}</span>
                                </label>
                            }
                        })
                        .collect_view()}
                </div>
            </fieldset>
            {move || {
                form.offered
                    .get()
                    .into_iter()
                    .filter_map(|id| types.iter().find(|k| k.id == id).cloned())
                    .map(|kind| {
                        let kid = kind.id.clone();
                        view! {
                            <fieldset class="plain">
                                <legend class="small">{format!("{} {}", kind.label, t("options.values_suffix"))}</legend>
                                <div class="checks">
                                    {kind
                                        .values
                                        .into_iter()
                                        .map(|value| {
                                            let pair = StoredValue::new((kid.clone(), value.id));
                                            view! {
                                                <label class="check">
                                                    <input
                                                        type="checkbox"
                                                        prop:checked=move || pair.with_value(|(k, v)| selection.with(|s| s.iter().any(|(sk, vs)| sk == k && vs.contains(v))))
                                                        on:change=move |event| {
                                                            let on = event_target_checked(&event);
                                                            let (k, v) = pair.get_value();
                                                            let order = form.option_types.with_value(|t| t.iter().find(|t| t.id == k).map(|t| t.values.iter().map(|v| v.id.clone()).collect::<Vec<_>>()).unwrap_or_default());
                                                            selection.update(|s| {
                                                                if let Some((_, vs)) = s.iter_mut().find(|(sk, _)| *sk == k) {
                                                                    vs.retain(|x| x != &v);
                                                                    if on {
                                                                        vs.push(v);
                                                                    }
                                                                    vs.sort_by_key(|x| order.iter().position(|o| o == x));
                                                                }
                                                            });
                                                        }
                                                    />
                                                    <span>{value.label}</span>
                                                </label>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            </fieldset>
                        }
                    })
                    .collect_view()
            }}
            <Show when=move || !form.offered.with(Vec::is_empty)>
                <div class="actions start">
                    <Button
                        variant=ButtonVariant::Outline
                        disabled=Signal::derive(move || count.get() == 0)
                        on_click=Callback::new(move |_| {
                            if needs_confirmation(count.get_untracked()) {
                                confirm.set(true);
                            } else {
                                generate.run(());
                            }
                        })
                    >
                        {t("options.generate")}
                    </Button>
                    <span class="eu-label">{move || format!("{} {}", count.get(), t("options.combinations"))}</span>
                </div>
            </Show>
            {move || {
                let n = count.get();
                view! {
                    <ConfirmDialog
                        open=confirm
                        title=t("options.generate")
                        message=t("options.confirm").replace("{count}", &n.to_string())
                        confirm_label=t("options.generate")
                        dismiss_label=t("options.keep")
                        on_confirm=generate
                    />
                }
            }}
        }
        .into_any()
    }

    fn variant_row(self, row: VariantForm, types: &[OptionType]) -> impl IntoView + use<> {
        let form = self.form;
        let off = !self.writable;
        let key = row.key;
        let saved = row.saved;
        let picks = row.picks;
        let types = types.to_vec();
        view! {
            <li class="variant">
                <div class="spread">
                    {self.row_name(&row)}
                    {move || saved.with(|v| v.as_ref().and_then(|v| v.sku.clone())).map(|sku| view! {
                        <Copyable value=sku label=t("product.copy_sku")/>
                    })}
                </div>
                <div class="pair">
                    <TextField id=format!("sku-{key}") label=t("product.sku") value=row.sku disabled=off error=error_for(row.errors, "sku")/>
                    {move || {
                        form.offered
                            .get()
                            .into_iter()
                            .filter_map(|id| types.iter().find(|k| k.id == id).cloned())
                            .map(|kind| {
                                let field = format!("option-{key}-{}", kind.id);
                                let kid = StoredValue::new(kind.id);
                                view! {
                                    <Field id=field.clone() label=kind.label>
                                        <select
                                            class="eu-input"
                                            id=field
                                            disabled=off
                                            prop:value=move || picks.with(|p| kid.with_value(|k| p.get(k).cloned().unwrap_or_default()))
                                            on:change=move |event| {
                                                let value = event_target_value(&event);
                                                picks.update(|p| {
                                                    if value.is_empty() {
                                                        p.remove(&kid.get_value());
                                                    } else {
                                                        p.insert(kid.get_value(), value);
                                                    }
                                                });
                                            }
                                        >
                                            <option value="">{t("options.none")}</option>
                                            {kind.values.into_iter().map(|v| {
                                                let selected = v.id.clone();
                                                view! {
                                                    <option
                                                        value=v.id
                                                        selected=move || picks.with_untracked(|p| kid.with_value(|k| p.get(k) == Some(&selected)))
                                                    >
                                                        {v.label}
                                                    </option>
                                                }
                                            }).collect_view()}
                                        </select>
                                    </Field>
                                }
                            })
                            .collect_view()
                    }}
                </div>
                {self.writable.then(|| view! {
                    <Show when=move || { form.variants.with(Vec::len) > 1 }>
                        <div class="actions">
                            <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| form.remove_variant(key))>
                                {t("product.remove_variant")}
                            </Button>
                        </div>
                    </Show>
                })}
            </li>
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeliveryProfile {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub is_default: bool,
}

/// What the Tax and delivery card offers.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveryOptions {
    pub taxes: Option<Vec<TaxCategory>>,
    profiles: Vec<DeliveryProfile>,
    physical: Option<String>,
    download: Option<String>,
}

impl DeliveryOptions {
    pub fn new(taxes: Option<Vec<TaxCategory>>, profiles: Vec<DeliveryProfile>) -> Self {
        let first = |kind: &str| {
            let of = || profiles.iter().filter(|p| p.kind == kind);
            of().find(|p| p.is_default)
                .or_else(|| of().next())
                .map(|p| p.id.clone())
        };
        Self {
            taxes,
            physical: first("shipping"),
            download: first("digital"),
            profiles,
        }
    }

    pub fn digital(&self, id: &str) -> bool {
        self.profiles
            .iter()
            .any(|p| p.id == id && p.kind == "digital")
    }

    /// The profile for a choice, keeping the saved one when it is already of that kind.
    pub fn choose(&self, digital: bool, saved: Option<&str>) -> String {
        let saved = saved.unwrap_or_default();
        if self.digital(saved) == digital {
            return saved.into();
        }
        let next = if digital {
            &self.download
        } else {
            &self.physical
        };
        next.clone().unwrap_or_default()
    }
}

/// Delivery profiles, with tax categories when the caller may read settings.
pub async fn delivery_options(
    api: &StoreClient,
    permissions: &Permissions,
) -> Result<DeliveryOptions, ClientError> {
    let taxes = if permissions.can("read_settings") {
        Some(settings_taxes::categories(api).await?)
    } else {
        None
    };
    Ok(DeliveryOptions::new(
        taxes,
        api::list(api, "/delivery_profiles").await?,
    ))
}

/// The largest download file the kernel stores.
pub const DIGITAL_MAX_BYTES: u64 = 6 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DigitalAsset {
    pub id: String,
    pub variant_id: String,
    pub filename: String,
    pub authorized_clicks: Option<i32>,
}

pub fn assets_path(product: &str) -> String {
    format!("/products/{}/digital_assets", encode(product))
}

/// Why a chosen download file cannot be uploaded.
pub fn file_refusal(size: u64) -> Option<&'static str> {
    match size {
        0 => Some(t("digital.empty_file")),
        size if size > DIGITAL_MAX_BYTES => Some(t("digital.too_large")),
        _ => None,
    }
}

/// A private file uploaded for an asset whose attach may not have finished.
#[derive(Clone)]
struct Uploaded {
    file: String,
    call: Call,
    key: String,
}

#[derive(Clone, Copy)]
pub struct AssetForm {
    pub variant: RwSignal<String>,
    pub limit: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    uploaded: StoredValue<Option<Uploaded>>,
}

impl AssetForm {
    pub fn new() -> Self {
        Self {
            variant: RwSignal::new(String::new()),
            limit: RwSignal::new(String::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            uploaded: StoredValue::new(None),
        }
    }

    /// Forgets an earlier upload once another file is chosen.
    pub fn chose(self) {
        self.uploaded.set_value(None);
    }

    /// The variant and limit of the next asset, or `None` after showing what is wrong.
    pub fn check(self, size: Option<u64>) -> Option<(String, Option<i32>)> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let variant = self.variant.get_untracked();
        let typed = self.limit.get_untracked();
        let mut found = Fields::new();
        if variant.is_empty() {
            found.insert("variant_id".into(), t("digital.choose_variant").into());
        }
        let refusal = match size {
            Some(size) => file_refusal(size),
            None => Some(t("digital.choose_file")),
        };
        if let Some(refusal) = refusal {
            found.insert("file".into(), refusal.into());
        }
        let limit = optional(&typed).and_then(|typed| {
            let limit = whole(typed).filter(|n| (1..=100_000).contains(n));
            if limit.is_none() {
                found.insert(
                    "authorized_clicks".into(),
                    t("digital.limit_invalid").into(),
                );
            }
            limit
        });
        (!invalid(self.errors, self.error, found, t("digital.upload_error")))
            .then_some((variant, limit))
    }

    /// Stores the file privately and attaches it to `product`.
    pub async fn upload(
        self,
        api: &StoreClient,
        product: &str,
        (variant, limit): (String, Option<i32>),
        (filename, content_type, bytes): (&str, &str, &[u8]),
    ) -> bool {
        let held = self.uploaded.try_get_value().flatten();
        let file = match &held {
            Some(held) => held.file.clone(),
            None => {
                #[derive(Deserialize)]
                struct File {
                    id: String,
                }
                match api
                    .upload_with_visibility::<File>(
                        Visibility::Private,
                        filename,
                        content_type,
                        bytes,
                    )
                    .await
                {
                    Ok(file) => file.id,
                    Err(err) => {
                        let mut fields = Fields::new();
                        if err.status() == Some(413) || err.code() == "file_too_large" {
                            fields.insert("file".into(), t("digital.too_large").into());
                        }
                        self.errors.try_set(fields);
                        self.error.try_set(Some(known_error(
                            &err,
                            &[],
                            t("digital.upload_error"),
                            &[],
                        )));
                        return false;
                    }
                }
            }
        };
        let call = Call::new(
            "POST",
            assets_path(product),
            Some(json!({ "variant_id": variant, "file_token": file, "authorized_clicks": limit })),
        );
        let key = match held {
            Some(held) if held.call == call => held.key,
            _ => new_idempotency_key(),
        };
        let result = api
            .request_with_key::<DigitalAsset>(call.method, &call.path, call.body.clone(), &key)
            .await;
        match result {
            Ok(_) => {
                self.uploaded.try_set_value(None);
                self.limit.try_set(String::new());
                true
            }
            Err(err) => {
                let keep = match err.code() {
                    "upload_not_found" | "attachment_must_be_private" | "file_too_large" => None,
                    _ => {
                        let open = unsettled(&err) || matches!(err.status(), Some(401 | 403 | 429));
                        Some(Uploaded {
                            file,
                            call,
                            key: if open { key } else { new_idempotency_key() },
                        })
                    }
                };
                self.uploaded.try_set_value(keep);
                self.errors.try_set(field_errors(&err));
                self.error.try_set(Some(known_error(
                    &err,
                    &[],
                    t("digital.upload_error"),
                    &["variant_id", "authorized_clicks"],
                )));
                false
            }
        }
    }
}

impl Default for AssetForm {
    fn default() -> Self {
        Self::new()
    }
}

/// Removes an asset. One already gone counts as removed.
pub async fn remove_asset(api: &StoreClient, product: &str, asset: &str) -> Result<(), String> {
    let path = format!("{}/{}", assets_path(product), encode(asset));
    match Call::new("DELETE", path, None).send::<Value>(api).await {
        Err(err) if err.code() != "not_found" => {
            Err(known_error(&err, &[], t("digital.remove_error"), &[]))
        }
        _ => Ok(()),
    }
}

/// The saved variants a download file can belong to.
pub fn asset_variants(form: ProductForm) -> Vec<(String, String)> {
    form.option_types.with_value(|types| {
        form.variants.with(|rows| {
            rows.iter()
                .enumerate()
                .filter_map(|(index, row)| {
                    row.saved.with(|saved| {
                        let v = saved.as_ref()?;
                        let mut name = picks_text(types, &picks_for(types, &v.option_value_ids));
                        if name.is_empty() {
                            name = if index == 0 {
                                t("product.default_variant").into()
                            } else {
                                format!("{} {}", t("product.variant"), index + 1)
                            };
                        }
                        Some((v.id.clone(), name))
                    })
                })
                .collect()
        })
    })
}

/// The Digital assets card, kept outside the card so toggling delivery keeps its state.
#[derive(Clone, Copy)]
struct Assets {
    editor: Editor,
    list: Load<Vec<DigitalAsset>>,
    form: AssetForm,
    uploading: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    removing: StoredValue<String>,
    confirm: RwSignal<bool>,
}

impl Assets {
    fn new(editor: Editor, digital: Memo<bool>) -> Self {
        let form = editor.form;
        let api = editor.api.get_value();
        // Reloads when the product is saved or its saved variants change.
        let product = Memo::new(move |_| form.saved.with(|p| p.as_ref().map(|p| p.id.clone())));
        let variants = Memo::new(move |_| {
            asset_variants(form)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        });
        let assets = AssetForm::new();
        Effect::new(move |_| {
            let ids = variants.get();
            if !assets.variant.with_untracked(|v| ids.contains(v)) {
                assets
                    .variant
                    .set(ids.into_iter().next().unwrap_or_default());
            }
        });
        let list = Load::new(move || {
            let (api, product) = (api.clone(), product.get().filter(|_| digital.get()));
            variants.track();
            async move {
                match product {
                    Some(id) => api::list::<DigitalAsset>(&api, &assets_path(&id)).await,
                    None => Ok(Vec::new()),
                }
            }
        });
        Self {
            editor,
            list,
            form: assets,
            uploading: RwSignal::new(false),
            error: RwSignal::new(None),
            notice: RwSignal::new(None),
            removing: StoredValue::new(String::new()),
            confirm: RwSignal::new(false),
        }
    }

    /// Runs one asset write, then shows the assets as they now are.
    fn run(self, done: &'static str, write: impl Future<Output = bool> + 'static) {
        let busy = self.editor.busy;
        let Some(product) = self.editor.form.id() else {
            return;
        };
        busy.set(true);
        self.error.set(None);
        self.notice.set(None);
        let api = self.editor.api.get_value();
        spawn_write(async move {
            let ok = write.await;
            let now = api::list::<DigitalAsset>(&api, &assets_path(&product)).await;
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            self.uploading.set(false);
            if ok {
                self.notice.set(Some(done.into()));
            }
            self.list.replace(now);
        });
    }

    fn view(self, existing: Memo<bool>, upload: bool) -> impl IntoView + use<> {
        let editor = self.editor;
        let busy = editor.busy;
        let form = self.form;
        let input = NodeRef::<leptos::html::Input>::new();
        // A rebuilt card has an empty file input.
        form.chose();
        let file_error = error_for(form.errors, "file");
        let send = move || {
            if busy.get_untracked() || !editor.writable {
                return;
            }
            let Some(product) = editor.form.id() else {
                return;
            };
            let file = input
                .get_untracked()
                .and_then(|i| i.files())
                .and_then(|f| f.get(0));
            let Some(target) = form.check(file.as_ref().map(|f| f.size() as u64)) else {
                return;
            };
            let Some(file) = file else { return };
            let api = editor.api.get_value();
            self.uploading.set(true);
            self.run(t("digital.added"), async move {
                let Ok(buffer) = wasm_bindgen_futures::JsFuture::from(file.array_buffer()).await
                else {
                    form.errors.try_set(Fields::from([(
                        "file".into(),
                        t("media.unreadable").into(),
                    )]));
                    form.error.try_set(Some(t("digital.upload_error").into()));
                    return false;
                };
                let bytes = web_sys::js_sys::Uint8Array::new(&buffer).to_vec();
                let ok = form
                    .upload(
                        &api,
                        &product,
                        target,
                        (&file.name(), &file.type_(), &bytes),
                    )
                    .await;
                if ok && let Some(input) = input.try_get_untracked().flatten() {
                    input.set_value("");
                }
                ok
            });
        };
        let on_remove = Callback::new(move |()| {
            let Some(product) = editor.form.id() else {
                return;
            };
            if busy.get_untracked() || !editor.writable {
                return;
            }
            let (api, asset) = (editor.api.get_value(), self.removing.get_value());
            self.run(t("digital.removed"), async move {
                match remove_asset(&api, &product, &asset).await {
                    Ok(()) => true,
                    Err(message) => {
                        self.error.try_set(Some(message));
                        false
                    }
                }
            });
        });
        let variant_error = error_for(form.errors, "variant_id");
        let variants = Memo::new(move |_| asset_variants(editor.form));
        view! {
            <Show
                when=move || existing.get()
                fallback=|| view! { <p class="eu-label">{t("digital.after_save")}</p> }
            >
                <Banner message=self.error/>
                <Banner message=self.notice tone="success"/>
                {self.list.view_as(None, t("digital.loading"), t("digital.error"), move |rows: Vec<DigitalAsset>| {
                    if rows.is_empty() {
                        return view! { <EmptyState heading=t("digital.empty") body=t("digital.empty_body")/> }.into_any();
                    }
                    view! {
                        <ul class="variant-list">
                            {rows.into_iter().map(|asset| {
                                let id = StoredValue::new(asset.id);
                                let variant = asset.variant_id;
                                let name = move || variants.with(|all| {
                                    all.iter().find(|(v, _)| *v == variant).map_or_else(|| t("options.none").to_owned(), |(_, n)| n.clone())
                                });
                                let limit = asset.authorized_clicks.map_or_else(|| t("digital.unlimited").to_owned(), |n| n.to_string());
                                view! {
                                    <li class="variant" aria-label=asset.filename.clone()>
                                        <strong class="breakable">{asset.filename.clone()}</strong>
                                        <div class="checks">
                                            <div class="line"><span class="eu-label">{t("product.variant")}</span><span class="breakable">{name}</span></div>
                                            <div class="line"><span class="eu-label">{t("digital.limit")}</span><span class="num">{limit}</span></div>
                                        </div>
                                        {editor.writable.then(|| view! {
                                            <div class="actions">
                                                <Button
                                                    variant=ButtonVariant::Destructive
                                                    disabled=busy
                                                    on_click=Callback::new(move |_| {
                                                        self.removing.set_value(id.get_value());
                                                        self.confirm.set(true);
                                                    })
                                                >
                                                    {t("digital.remove")}
                                                </Button>
                                            </div>
                                        })}
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                })}
                {upload.then(|| view! {
                    <form
                        class="stack divider"
                        aria-label=t("digital.upload")
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            send();
                        }
                    >
                        <Banner message=form.error/>
                        <p class="eu-label">{t("digital.help")}</p>
                        <div class="pair">
                            <Field id="digital-variant" label=t("product.variant") error=variant_error>
                                <select
                                    class="eu-input"
                                    id="digital-variant"
                                    aria-invalid=move || variant_error.with(Option::is_some).then_some("true")
                                    aria-describedby=move || variant_error.with(Option::is_some).then_some("digital-variant-error")
                                    on:change=move |event| form.variant.set(event_target_value(&event))
                                >
                                    {move || variants.get().into_iter().map(|(id, name)| {
                                        let own = id.clone();
                                        view! { <option value=id prop:selected=move || form.variant.with(|v| *v == own)>{name}</option> }
                                    }).collect_view()}
                                </select>
                            </Field>
                            <TextField
                                id="digital-limit"
                                label=t("digital.limit_optional")
                                value=form.limit
                                error=error_for(form.errors, "authorized_clicks")
                            />
                        </div>
                        <Field id="digital-file" label=t("digital.file") error=file_error>
                            <input
                                class="eu-input"
                                id="digital-file"
                                type="file"
                                node_ref=input
                                aria-invalid=move || file_error.with(Option::is_some).then_some("true")
                                aria-describedby=move || file_error.with(Option::is_some).then_some("digital-file-error")
                                on:change=move |_| form.chose()
                            />
                        </Field>
                        <div class="actions start">
                            <Button variant=ButtonVariant::Outline submit=true disabled=busy loading=self.uploading>
                                {move || if self.uploading.get() { t("digital.uploading") } else { t("digital.upload") }}
                            </Button>
                        </div>
                    </form>
                })}
                {editor.writable.then(|| view! {
                    <ConfirmDialog
                        open=self.confirm
                        title=t("digital.remove")
                        message=t("digital.remove_confirm")
                        confirm_label=t("digital.remove")
                        dismiss_label=t("digital.keep")
                        destructive=true
                        on_confirm=on_remove
                    />
                })}
            </Show>
        }
    }
}
