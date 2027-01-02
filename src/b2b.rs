//! Catalog and price-list screens.

use ecom_dashboard_core::{RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, encode};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, EmptyState, Fields, Header, LinkButton, Select, error_for, field_errors,
    spawn_write, write_error,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Catalog {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub minimum_order_quantity: Option<i32>,
    pub order_multiple: Option<i32>,
    pub products_count: i32,
    pub price_list_id: Option<String>,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Assignment {
    pub id: String,
    pub audience_type: String,
    pub customer_group_id: Option<String>,
    pub company_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CatalogProduct {
    pub product_id: String,
    pub name: String,
    #[serde(default)]
    pub variants: Vec<CatalogVariant>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CatalogVariant {
    pub variant_id: String,
    pub price: Option<Money>,
    pub source: Option<String>,
    #[serde(default)]
    pub breaks: Vec<PriceBreak>,
    pub quantity_rule: Option<QuantityRule>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PriceBreak {
    pub min_quantity: i32,
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct QuantityRule {
    pub minimum_order_quantity: Option<i32>,
    pub order_multiple: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PriceList {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub status: String,
    pub catalog_id: Option<String>,
    pub standalone: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PriceListProduct {
    pub product_id: String,
    pub variant_id: String,
    pub min_quantity: i32,
    pub amount: Option<String>,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Named {
    pub id: String,
    pub name: String,
}

fn creating(writable: bool) -> Memo<bool> {
    let location = use_location();
    Memo::new(move |_| {
        writable
            && location.search.with(|q| {
                q.trim_start_matches('?')
                    .split('&')
                    .any(|pair| pair == "new" || pair.starts_with("new="))
            })
    })
}

fn parse_qty(raw: &str) -> Option<i32> {
    let raw = raw.trim();
    if raw.is_empty() {
        None
    } else {
        raw.parse().ok()
    }
}

/// Names exactly one customer group or one company.
pub fn assignment_body(kind: &str, id: &str) -> Option<Value> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    match kind {
        "customer_group" => Some(json!({ "audience_type": "customer_group", "audience_id": id })),
        "company" => Some(json!({ "audience_type": "company", "audience_id": id })),
        _ => None,
    }
}

pub fn catalogs_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let list = load_with(tenant.api.clone(), |api| async move {
        api::list::<Catalog>(&api, "/catalogs").await
    });
    let creating = creating(writable);
    let here = tenant.href("products/catalogs");
    let create = {
        let href = format!("{here}?new");
        move || view! { <LinkButton href=href.clone() label=t("catalogs.create")/> }
    };
    let name = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let errors = RwSignal::new(Fields::new());
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let form = move || {
        if !creating.get() {
            return None;
        }
        Some(view! {
            <form class="eu-card stack" aria-label=t("catalogs.create") novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() { return; }
                    busy.set(true);
                    errors.set(Fields::new());
                    error.set(None);
                    let api = api.get_value();
                    spawn_write(async move {
                        let body = json!({ "name": name.get_untracked() });
                        match api.request::<Catalog>("POST", "/catalogs", Some(body)).await {
                            Ok(catalog) => {
                                busy.try_set(false);
                                nav.with_value(|ctx| ctx.navigate(store.with_value(|s| {
                                    ecom_dashboard_core::store_href(s, &format!("products/catalogs/{}", encode(&catalog.id)))
                                })));
                            }
                            Err(err) => {
                                busy.try_set(false);
                                errors.try_set(field_errors(&err));
                                error.try_set(Some(write_error(&err, t("common.save_error"), &["name"])));
                            }
                        }
                    });
                }>
                <h2>{t("catalogs.create")}</h2>
                <Banner message=error/>
                <TextField id="catalog-name" label=t("catalogs.name") value=name required=true disabled=busy error=error_for(errors, "name")/>
                <div class="actions">
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| {
                        nav.with_value(|ctx| ctx.navigate(store.with_value(|s| ecom_dashboard_core::store_href(s, "products/catalogs"))));
                    })>{t("common.close_form")}</Button>
                    <Button submit=true loading=busy>{t("catalogs.create")}</Button>
                </div>
            </form>
        })
    };
    let create_header = create.clone();
    let create_empty = create.clone();
    view! {
        <div class="stack page">
            <Header title=t("catalogs.title")>
                { { let create_header = create_header.clone(); move || (writable && !creating.get() && list.state.with(|s| matches!(s, Some(Ok(rows)) if !rows.is_empty()))).then(create_header.clone()) } }
            </Header>
            {form}
            {list.view(Some(3), move |rows: Vec<Catalog>| {
                if rows.is_empty() {
                    let create = create_empty.clone();
                    return view! {
                        <EmptyState heading=t("catalogs.empty") body=t("catalogs.empty_body")>
                            {move || (writable && !creating.get()).then(create.clone())}
                        </EmptyState>
                    }.into_any();
                }
                let count = rows.len();
                let href = |id: &str| store.with_value(|s| ecom_dashboard_core::store_href(s, &format!("products/catalogs/{}", encode(id))));
                let body = rows.into_iter().map(|row| {
                    let link = href(&row.id);
                    view! {
                        <tr>
                            <td><a class="clamp" href=link>{row.name}</a></td>
                            <td>{row.status}</td>
                            <td>{row.products_count.to_string()}</td>
                        </tr>
                    }
                }).collect_view();
                view! {
                    <p class="eu-label">{items(count)}</p>
                    <Table columns=vec![t("col.name"), t("col.status"), t("catalogs.products")]>{body}</Table>
                }.into_any()
            })}
        </div>
    }
}

pub fn catalog_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let id = ctx.id.clone().unwrap_or_default();
    let path = format!("/catalogs/{}", encode(&id));
    let detail = load_with(tenant.api.clone(), {
        let path = path.clone();
        move |api| {
            let path = path.clone();
            async move { api.get::<Catalog>(&path).await }
        }
    });
    view! {
        <div class="stack page">
            {detail.view(Some(4), move |catalog: Catalog| {
                catalog_detail(
                    tenant.api.clone(),
                    tenant.api.store_id().to_owned(),
                    writable,
                    catalog,
                    detail,
                )
            })}
        </div>
    }
}

fn catalog_detail(
    api: StoreClient,
    store: String,
    writable: bool,
    catalog: Catalog,
    detail: crate::ui::Load<Catalog>,
) -> impl IntoView {
    let id = catalog.id.clone();
    let products = load_with(api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                let currency = api::context(&api).await?.default_currency;
                api::list::<CatalogProduct>(
                    &api,
                    &format!(
                        "/catalogs/{}/products?currency={}",
                        encode(&id),
                        encode(&currency)
                    ),
                )
                .await
            }
        }
    });
    let shop = load_with(
        api.clone(),
        |api| async move { api::products(&api, "").await },
    );
    let groups = load_with(api.clone(), |api| async move {
        api::list::<Named>(&api, "/customer_groups").await
    });
    let companies = load_with(api.clone(), |api| async move {
        api::list::<Named>(&api, "/companies").await
    });
    let name = RwSignal::new(catalog.name.clone());
    let description = RwSignal::new(catalog.description.clone().unwrap_or_default());
    let minimum = RwSignal::new(
        catalog
            .minimum_order_quantity
            .map(|n| n.to_string())
            .unwrap_or_default(),
    );
    let multiple = RwSignal::new(
        catalog
            .order_multiple
            .map(|n| n.to_string())
            .unwrap_or_default(),
    );
    let product = RwSignal::new(String::new());
    let audience_kind = RwSignal::new("company".to_owned());
    let audience_id = RwSignal::new(String::new());
    let rule_variant = RwSignal::new(String::new());
    let rule_min = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<String>);
    let api_store = StoredValue::new(api);
    let catalog_id = StoredValue::new(id);
    let status = catalog.status.clone();
    let price_list = catalog.price_list_id.clone();
    let assignments = catalog.assignments.clone();
    view! {
        <Header title=t("catalogs.detail")/>
        <Banner message=error/>
        {move || notice.get().map(|text| view! { <p class="eu-label">{text}</p> })}
        <Card title=t("catalogs.details")>
            <p>{t("col.status")} ": " {status.clone()}</p>
            {price_list.clone().map(|list| {
                let href = ecom_dashboard_core::store_href(
                    &store,
                    &format!("products/price-lists/{}", encode(&list)),
                );
                view! { <p><a href=href>{t("catalogs.open_price_list")}</a></p> }
            })}
            <TextField id="catalog-edit-name" label=t("catalogs.name") value=name disabled=Signal::derive(move || !writable || busy.get())/>
            <TextField id="catalog-edit-description" label=t("catalogs.description") value=description disabled=Signal::derive(move || !writable || busy.get())/>
            <TextField id="catalog-min" label=t("catalogs.minimum") value=minimum disabled=Signal::derive(move || !writable || busy.get())/>
            <TextField id="catalog-multiple" label=t("catalogs.multiple") value=multiple disabled=Signal::derive(move || !writable || busy.get())/>
            {writable.then(|| view! {
                <div class="actions">
                    <Button disabled=busy on_click=Callback::new(move |_| {
                        busy.set(true);
                        error.set(None);
                        let api = api_store.get_value();
                        let id = catalog_id.get_value();
                        spawn_write(async move {
                            let body = json!({
                                "name": name.get_untracked(),
                                "description": description.get_untracked(),
                                "minimum_order_quantity": parse_qty(&minimum.get_untracked()),
                                "order_multiple": parse_qty(&multiple.get_untracked()),
                            });
                            match api.request::<Catalog>("PATCH", &format!("/catalogs/{}", encode(&id)), Some(body)).await {
                                Ok(_) => { busy.try_set(false); notice.try_set(Some(t("catalogs.saved").into())); detail.reload(); }
                                Err(err) => { busy.try_set(false); error.try_set(Some(write_error(&err, t("common.save_error"), &[]))); }
                            }
                        });
                    })
                    >
                        {t("catalogs.save")}
                    </Button>
                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| {
                        let path = if status == "active" { "deactivate" } else { "activate" };
                        busy.set(true);
                        let api = api_store.get_value();
                        let id = catalog_id.get_value();
                        spawn_write(async move {
                            match api.request::<Catalog>("POST", &format!("/catalogs/{}/{}", encode(&id), path), Some(json!({}))).await {
                                Ok(_) => { busy.try_set(false); detail.reload(); }
                                Err(err) => { busy.try_set(false); error.try_set(Some(write_error(&err, t("common.save_error"), &[]))); }
                            }
                        });
                    })
                    >
                        {if catalog.status == "active" { t("catalogs.deactivate") } else { t("catalogs.activate") }}
                    </Button>
                </div>
            })}
        </Card>
        <Card title=t("catalogs.assortment")>
            {products.view(Some(2), move |rows: Vec<CatalogProduct>| {
                if rows.is_empty() {
                    return view! { <p>{t("catalogs.no_products")}</p> }.into_any();
                }
                let body = rows.into_iter().map(|row| {
                    let variant = row.variants.first().cloned();
                    let price = variant.as_ref().and_then(|v| v.price.as_ref()).map(|m| m.amount.clone()).unwrap_or_default();
                    let rule = variant.as_ref().and_then(|v| v.quantity_rule.as_ref()).and_then(|r| r.minimum_order_quantity).map(|n| n.to_string()).unwrap_or_default();
                    let product_id = row.product_id.clone();
                    view! {
                        <tr>
                            <td>{row.name}</td>
                            <td>{price}</td>
                            <td>{rule}</td>
                            <td>{writable.then(|| {
                                let product_id = product_id.clone();
                                view! {
                                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                        let api = api_store.get_value();
                                        let id = catalog_id.get_value();
                                        let product_id = product_id.clone();
                                        spawn_write(async move {
                                            let _ = api.request::<Value>("DELETE", &format!("/catalogs/{}/products", encode(&id)), Some(json!({ "product_ids": [product_id] }))).await;
                                            products.reload();
                                            detail.reload();
                                        });
                                    })
                    >
                        {t("catalogs.remove_product")}
                    </Button>
                                }
                            })}</td>
                        </tr>
                    }
                }).collect_view();
                view! { <Table columns=vec![t("col.name"), t("col.price"), t("catalogs.minimum"), t("col.actions")]>{body}</Table> }.into_any()
            })}
            {writable.then(|| view! {
                <form class="stack" aria-label=t("catalogs.add_product") on:submit=move |event| {
                    event.prevent_default();
                    let product_id = product.get_untracked();
                    if product_id.is_empty() { return; }
                    let api = api_store.get_value();
                    let id = catalog_id.get_value();
                    spawn_write(async move {
                        match api.request::<Value>("POST", &format!("/catalogs/{}/products", encode(&id)), Some(json!({ "product_ids": [product_id] }))).await {
                            Ok(_) => { products.reload(); detail.reload(); }
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="catalog-product" label=t("catalogs.product") value=product blank=t("catalogs.choose_product")
                        options=Signal::derive(move || shop.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect())/>
                    <Button submit=true>{t("catalogs.add_product")}</Button>
                </form>
            })}
        </Card>
        <Card title=t("catalogs.quantity_rules")>
            {writable.then(|| view! {
                <form class="stack" aria-label=t("catalogs.save_rule") on:submit=move |event| {
                    event.prevent_default();
                    let variant_id = rule_variant.get_untracked();
                    if variant_id.is_empty() { return; }
                    let api = api_store.get_value();
                    let id = catalog_id.get_value();
                    spawn_write(async move {
                        let body = json!({ "terms": [{ "variant_id": variant_id, "minimum_order_quantity": parse_qty(&rule_min.get_untracked()) }] });
                        match api.request::<Value>("PUT", &format!("/catalogs/{}/quantity_rules", encode(&id)), Some(body)).await {
                            Ok(_) => { products.reload(); notice.set(Some(t("catalogs.rule_saved").into())); }
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="catalog-rule-variant" label=t("catalogs.variant") value=rule_variant blank=t("catalogs.choose_variant")
                        options=Signal::derive(move || products.state.get().and_then(Result::ok).unwrap_or_default().into_iter().flat_map(|p| {
                            p.variants.into_iter().map(move |v| (v.variant_id, p.name.clone()))
                        }).collect())/>
                    <TextField id="catalog-rule-min" label=t("catalogs.rule_minimum") value=rule_min/>
                    <Button submit=true>{t("catalogs.save_rule")}</Button>
                </form>
            })}
        </Card>
        <Card title=t("catalogs.audience")>
            {assignments.clone().into_iter().map(|assignment| {
                let label = if assignment.audience_type == "company" {
                    format!("{} {}", t("catalogs.company"), assignment.company_id.clone().unwrap_or_default())
                } else {
                    format!("{} {}", t("catalogs.group"), assignment.customer_group_id.clone().unwrap_or_default())
                };
                let assignment_id = assignment.id.clone();
                view! {
                    <p>
                        {label}
                        {writable.then(|| view! {
                            <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                let api = api_store.get_value();
                                let assignment_id = assignment_id.clone();
                                spawn_write(async move {
                                    let _ = api.request::<Value>("DELETE", &format!("/catalog_assignments/{}", encode(&assignment_id)), None).await;
                                    detail.reload();
                                });
                            })
                    >
                        {t("catalogs.unassign")}
                    </Button>
                        })}
                    </p>
                }
            }).collect_view()}
            {(writable && assignments.is_empty()).then(|| view! {
                <form class="stack" aria-label=t("catalogs.assign") on:submit=move |event| {
                    event.prevent_default();
                    let Some(body) = assignment_body(&audience_kind.get_untracked(), &audience_id.get_untracked()) else { return; };
                    let api = api_store.get_value();
                    let id = catalog_id.get_value();
                    spawn_write(async move {
                        match api.request::<Assignment>("POST", &format!("/catalogs/{}/assign", encode(&id)), Some(body)).await {
                            Ok(_) => detail.reload(),
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="catalog-audience-kind" label=t("catalogs.audience_kind") value=audience_kind blank=""
                        options=Signal::derive(|| vec![("company".into(), t("catalogs.company").into()), ("customer_group".into(), t("catalogs.group").into())])/>
                    <Select id="catalog-audience-id" label=t("catalogs.audience_id") value=audience_id blank=t("catalogs.choose_audience")
                        options=Signal::derive(move || {
                            if audience_kind.get() == "company" {
                                companies.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|c| (c.id, c.name)).collect()
                            } else {
                                groups.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|g| (g.id, g.name)).collect()
                            }
                        })/>
                    <Button submit=true>{t("catalogs.assign")}</Button>
                </form>
            })}
        </Card>
    }
}

pub fn price_lists_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let list = load_with(tenant.api.clone(), |api| async move {
        let rows = api::list::<PriceList>(&api, "/price_lists").await?;
        let catalogs = api::list::<Catalog>(&api, "/catalogs").await?;
        Ok((rows, catalogs))
    });
    let creating = creating(writable);
    let here = tenant.href("products/price-lists");
    let create = {
        let href = format!("{here}?new");
        move || view! { <LinkButton href=href.clone() label=t("price_lists.create")/> }
    };
    let name = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let errors = RwSignal::new(Fields::new());
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let create_header = create.clone();
    let create_empty = create.clone();
    view! {
        <div class="stack page">
            <Header title=t("price_lists.title")>
                { { let create_header = create_header.clone(); move || (writable && !creating.get() && list.state.with(|s| matches!(s, Some(Ok((rows, _))) if !rows.is_empty()))).then(create_header.clone()) } }
            </Header>
            {move || creating.get().then(|| view! {
                <form class="eu-card stack" aria-label=t("price_lists.create") novalidate
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() { return; }
                        busy.set(true);
                        let api = api.get_value();
                        spawn_write(async move {
                            match api.request::<PriceList>("POST", "/price_lists", Some(json!({ "name": name.get_untracked() }))).await {
                                Ok(list) => {
                                    busy.try_set(false);
                                    nav.with_value(|ctx| ctx.navigate(store.with_value(|s| ecom_dashboard_core::store_href(s, &format!("products/price-lists/{}", encode(&list.id))))));
                                }
                                Err(err) => {
                                    busy.try_set(false);
                                    errors.try_set(field_errors(&err));
                                    error.try_set(Some(write_error(&err, t("common.save_error"), &["name"])));
                                }
                            }
                        });
                    }>
                    <h2>{t("price_lists.create")}</h2>
                    <Banner message=error/>
                    <TextField id="price-list-name" label=t("price_lists.name") value=name required=true disabled=busy error=error_for(errors, "name")/>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| {
                            nav.with_value(|ctx| ctx.navigate(store.with_value(|s| ecom_dashboard_core::store_href(s, "products/price-lists"))));
                        })>{t("common.close_form")}</Button>
                        <Button submit=true loading=busy>{t("price_lists.create")}</Button>
                    </div>
                </form>
            })}
            {list.view(Some(3), move |(rows, catalogs): (Vec<PriceList>, Vec<Catalog>)| {
                if rows.is_empty() {
                    let create = create_empty.clone();
                    return view! {
                        <EmptyState heading=t("price_lists.empty") body=t("price_lists.empty_body")>
                            {move || (writable && !creating.get()).then(create.clone())}
                        </EmptyState>
                    }.into_any();
                }
                let count = rows.len();
                let body = rows.into_iter().map(|row| {
                    let link = store.with_value(|s| ecom_dashboard_core::store_href(s, &format!("products/price-lists/{}", encode(&row.id))));
                    let owner = row
                        .catalog_id
                        .as_ref()
                        .and_then(|id| catalogs.iter().find(|catalog| &catalog.id == id))
                        .map(|catalog| catalog.name.clone())
                        .unwrap_or_else(|| t("price_lists.standalone").into());
                    view! {
                        <tr>
                            <td><a class="clamp" href=link>{row.name}</a></td>
                            <td>{row.status}</td>
                            <td>{owner}</td>
                        </tr>
                    }
                }).collect_view();
                view! {
                    <p class="eu-label">{items(count)}</p>
                    <Table columns=vec![t("col.name"), t("col.status"), t("price_lists.catalog")]>{body}</Table>
                }.into_any()
            })}
        </div>
    }
}

pub fn price_list_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let id = ctx.id.clone().unwrap_or_default();
    let detail = load_with(tenant.api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api.get::<PriceList>(&format!("/price_lists/{}", encode(&id)))
                    .await
            }
        }
    });
    view! {
        <div class="stack page">
            {detail.view(Some(3), move |list: PriceList| {
                price_list_detail(
                    tenant.api.clone(),
                    tenant.api.store_id().to_owned(),
                    writable,
                    list,
                    detail,
                )
            })}
        </div>
    }
}

fn price_list_detail(
    api: StoreClient,
    store: String,
    writable: bool,
    list: PriceList,
    detail: crate::ui::Load<PriceList>,
) -> impl IntoView {
    let products = load_with(api.clone(), {
        let id = list.id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api::list::<PriceListProduct>(
                    &api,
                    &format!("/price_lists/{}/products", encode(&id)),
                )
                .await
            }
        }
    });
    let shop = load_with(
        api.clone(),
        |api| async move { api::products(&api, "").await },
    );
    let product = RwSignal::new(String::new());
    let variant = RwSignal::new(String::new());
    let quantity = RwSignal::new("1".to_owned());
    let amount = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let api_store = StoredValue::new(api);
    let list_id = StoredValue::new(list.id.clone());
    let status = list.status.clone();
    view! {
        <Header title=t("price_lists.detail")/>
        <Banner message=error/>
        <Card title=t("price_lists.details")>
            <p>{list.name.clone()}</p>
            <p>{t("col.status")} ": " {status.clone()}</p>
            {list.catalog_id.clone().map(|catalog| {
                let href = ecom_dashboard_core::store_href(
                    &store,
                    &format!("products/catalogs/{}", encode(&catalog)),
                );
                view! { <p><a href=href>{t("price_lists.open_catalog")}</a></p> }
            })}
            {writable.then(|| view! {
                <Button disabled=busy on_click=Callback::new(move |_| {
                    let path = if status == "active" { "deactivate" } else { "activate" };
                    let api = api_store.get_value();
                    let id = list_id.get_value();
                    busy.set(true);
                    spawn_write(async move {
                        match api.request::<PriceList>("POST", &format!("/price_lists/{}/{}", encode(&id), path), Some(json!({}))).await {
                            Ok(_) => { busy.try_set(false); detail.reload(); }
                            Err(err) => { busy.try_set(false); error.try_set(Some(write_error(&err, t("common.save_error"), &[]))); }
                        }
                    });
                })
                    >
                        {if list.status == "active" { t("price_lists.deactivate") } else { t("price_lists.activate") }}
                    </Button>
            })}
        </Card>
        <Card title=t("price_lists.breaks")>
            {products.view(Some(2), move |rows: Vec<PriceListProduct>| {
                if rows.is_empty() {
                    return view! { <p>{t("price_lists.no_products")}</p> }.into_any();
                }
                let body = rows.into_iter().map(|row| {
                    view! {
                        <tr>
                            <td>{row.variant_id}</td>
                            <td>{row.min_quantity.to_string()}</td>
                            <td>{row.amount.unwrap_or_default()}</td>
                        </tr>
                    }
                }).collect_view();
                view! { <Table columns=vec![t("catalogs.variant"), t("price_lists.min_quantity"), t("col.price")]>{body}</Table> }.into_any()
            })}
            {writable.then(|| view! {
                <form class="stack" aria-label=t("price_lists.add_product") on:submit=move |event| {
                    event.prevent_default();
                    let product_id = product.get_untracked();
                    if product_id.is_empty() { return; }
                    let api = api_store.get_value();
                    let id = list_id.get_value();
                    spawn_write(async move {
                        match api.request::<Value>("POST", &format!("/price_lists/{}/add_products", encode(&id)), Some(json!({ "product_ids": [product_id] }))).await {
                            Ok(_) => products.reload(),
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="price-list-product" label=t("catalogs.product") value=product blank=t("catalogs.choose_product")
                        options=Signal::derive(move || shop.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|p| (p.id, p.name)).collect())/>
                    <Button submit=true>{t("price_lists.add_product")}</Button>
                </form>
                <form class="stack" aria-label=t("price_lists.save_break") on:submit=move |event| {
                    event.prevent_default();
                    let variant_id = variant.get_untracked();
                    let min_quantity = parse_qty(&quantity.get_untracked()).unwrap_or(1);
                    let price = amount.get_untracked();
                    if variant_id.is_empty() || price.trim().is_empty() { return; }
                    let api = api_store.get_value();
                    let id = list_id.get_value();
                    spawn_write(async move {
                        match api::context(&api).await {
                            Ok(context) => {
                                let body = json!({ "prices": [{
                                    "variant_id": variant_id,
                                    "price_list_id": id,
                                    "min_quantity": min_quantity,
                                    "price": { "amount": price, "currency": context.default_currency }
                                }]});
                                match api.request::<Value>("POST", "/prices/bulk_upsert", Some(body)).await {
                                    Ok(_) => products.reload(),
                                    Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                                }
                            }
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="price-list-variant" label=t("catalogs.variant") value=variant blank=t("catalogs.choose_variant")
                        options=Signal::derive(move || {
                            let mut seen = Vec::new();
                            for row in products.state.get().and_then(Result::ok).unwrap_or_default() {
                                if !seen.iter().any(|(id, _)| id == &row.variant_id) {
                                    seen.push((row.variant_id.clone(), row.variant_id));
                                }
                            }
                            seen
                        })/>
                    <TextField id="price-list-qty" label=t("price_lists.min_quantity") value=quantity/>
                    <TextField id="price-list-amount" label=t("col.price") value=amount/>
                    <Button submit=true>{t("price_lists.save_break")}</Button>
                </form>
            })}
        </Card>
    }
}
