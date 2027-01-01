use ecom_dashboard_core::{RouteCtx, TenantCtx};
use ecom_ui::{Button, ButtonVariant, MoneyText, Table, TextField};
use leptos::prelude::*;

use crate::api::{self, Context, Product};
use crate::locale::{items, t};
use crate::settings_imports::ListCsvActions;
use crate::ui::{Badge, EmptyState, Header, LinkButton, Load, date};

pub fn tenant(ctx: &RouteCtx) -> TenantCtx {
    ctx.tenant.clone().expect("store routes carry a tenant")
}

/// Runs `load` with the page's API client whenever its inputs change.
pub fn load_with<T, F, Fut>(api: ecom_dashboard_core::StoreClient, load: F) -> Load<T>
where
    T: Send + Sync + 'static,
    F: Fn(ecom_dashboard_core::StoreClient) -> Fut + 'static,
    Fut: Future<Output = Result<T, ecom_dashboard_core::ClientError>> + 'static,
{
    Load::new(move || load(api.clone()))
}

/// The header action once the list has loaded, unless the empty state shows it.
pub fn header_action<T: Send + Sync + 'static>(load: Load<Vec<T>>, allowed: bool) -> Signal<bool> {
    Signal::derive(move || {
        allowed
            && load.state.with(|state| match state {
                None => false,
                Some(Ok(rows)) => !rows.is_empty(),
                Some(Err(_)) => true,
            })
    })
}

pub fn product_rows(
    rows: Vec<Product>,
    href: &dyn Fn(&str) -> String,
    context: &Context,
) -> impl IntoView + use<> {
    let columns = vec![
        t("col.name"),
        t("col.status"),
        t("col.price"),
        t("col.updated"),
    ];
    let body = rows
        .into_iter()
        .map(|p| {
            let link = href(&format!("products/{}", p.id));
            view! {
                <tr>
                    <td>
                        <a class="clamp" href=link>{p.name}</a>
                    </td>
                    <td><Badge status=p.status/></td>
                    <td>
                        {match p.price {
                            Some(price) => view! { <MoneyText amount=price.amount currency=price.currency/> }.into_any(),
                            None => view! { <span class="muted">{t("product.unavailable")}</span> }.into_any(),
                        }}
                    </td>
                    <td><span class="eu-label">{date(&p.updated_at, &context.timezone)}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=columns>{body}</Table> }
}

pub fn products_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_products");
    let new_href = tenant.href("products/new");
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let context = load_with(
        tenant.api.clone(),
        |api| async move { api::context(&api).await },
    );
    let list = load_with(tenant.api.clone(), move |api| {
        let term = search.get();
        async move { api::products(&api, &term).await }
    });
    let create = move || view! { <LinkButton href=new_href.clone() label=t("products.create")/> };
    let readable = tenant.permissions.can("read_products");
    let import_href = tenant.href("settings/imports?import=new&kind=products");
    let api = tenant.api.clone();
    let header = {
        let shown = header_action(list, writable);
        let create = create.clone();
        move || (shown.get() || (writable && !search.with(String::is_empty))).then(create.clone())
    };
    let tenant = StoredValue::new(tenant);
    view! {
        <div class="stack page">
            <Header title=t("products.title")>{header}</Header>
            <ListCsvActions
                api=api.clone()
                kind="products"
                write=writable
                read=readable
                href=import_href.clone()
                search=search
            />
            <form
                class="search"
                role="search"
                on:submit=move |event| {
                    event.prevent_default();
                    let term = input.get_untracked().trim().to_owned();
                    if term == search.get_untracked() {
                        list.reload();
                    } else {
                        search.set(term);
                    }
                }
            >
                <TextField id="search" label=t("products.search") value=input kind="search"/>
                <Button variant=ButtonVariant::Outline submit=true>{t("products.search_submit")}</Button>
            </form>
            {context.view(Some(4), move |context| {
                let create = create.clone();
                list.view(Some(4), move |rows: Vec<Product>| {
                    if rows.is_empty() {
                        if !search.get_untracked().is_empty() {
                            return view! { <EmptyState heading=t("products.no_match") body=t("products.no_match_body")/> }.into_any();
                        }
                        let create = create.clone();
                        return view! {
                            <EmptyState heading=t("products.empty") body=t("products.empty_body")>
                                {writable.then(create)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    let count = items(rows.len());
                    let href = move |path: &str| tenant.with_value(|t| t.href(path));
                    view! {
                        <p class="eu-label">{count}</p>
                        {product_rows(rows, &href, &context)}
                    }
                    .into_any()
                })
            })}
        </div>
    }
}
