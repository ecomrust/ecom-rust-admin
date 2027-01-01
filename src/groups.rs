//! Customer group screens.

use ecom_dashboard_core::RouteCtx;
use ecom_ui::{Button, ButtonVariant, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, encode};
use crate::customers::Customer;
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, EmptyState, Fields, Header, LinkButton, Select, error_for, field_errors,
    spawn_write, write_error,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CustomerGroup {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub customers_count: i32,
    #[serde(default)]
    pub customer_ids: Vec<String>,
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

pub fn groups_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_customers");
    let list = load_with(tenant.api.clone(), |api| async move {
        api::list::<CustomerGroup>(&api, "/customer_groups").await
    });
    let creating = creating(writable);
    let here = tenant.href("customers/groups");
    let create = {
        let href = format!("{here}?new");
        move || view! { <LinkButton href=href.clone() label=t("groups.create")/> }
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
            <Header title=t("groups.title")>
                { { let create_header = create_header.clone(); move || (writable && !creating.get() && list.state.with(|s| matches!(s, Some(Ok(rows)) if !rows.is_empty()))).then(create_header.clone()) } }
            </Header>
            {move || creating.get().then(|| view! {
                <form class="eu-card stack" aria-label=t("groups.create") novalidate
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() { return; }
                        busy.set(true);
                        let api = api.get_value();
                        spawn_write(async move {
                            match api.request::<CustomerGroup>("POST", "/customer_groups", Some(json!({ "name": name.get_untracked() }))).await {
                                Ok(group) => {
                                    busy.try_set(false);
                                    nav.with_value(|ctx| ctx.navigate(store.with_value(|s| {
                                        ecom_dashboard_core::store_href(s, &format!("customers/groups/{}", encode(&group.id)))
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
                    <h2>{t("groups.create")}</h2>
                    <Banner message=error/>
                    <TextField id="group-name" label=t("groups.name") value=name required=true disabled=busy error=error_for(errors, "name")/>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| {
                            nav.with_value(|ctx| ctx.navigate(store.with_value(|s| ecom_dashboard_core::store_href(s, "customers/groups"))));
                        })>{t("common.close_form")}</Button>
                        <Button submit=true loading=busy>{t("groups.create")}</Button>
                    </div>
                </form>
            })}
            {list.view(Some(3), move |rows: Vec<CustomerGroup>| {
                if rows.is_empty() {
                    let create = create_empty.clone();
                    return view! {
                        <EmptyState heading=t("groups.empty") body=t("groups.empty_body")>
                            {move || (writable && !creating.get()).then(create.clone())}
                        </EmptyState>
                    }.into_any();
                }
                let count = rows.len();
                let body = rows.into_iter().map(|row| {
                    let link = store.with_value(|s| ecom_dashboard_core::store_href(s, &format!("customers/groups/{}", encode(&row.id))));
                    view! {
                        <tr>
                            <td><a class="clamp" href=link>{row.name}</a></td>
                            <td>{row.customers_count.to_string()}</td>
                        </tr>
                    }
                }).collect_view();
                view! {
                    <p class="eu-label">{items(count)}</p>
                    <Table columns=vec![t("col.name"), t("groups.members")]>{body}</Table>
                }.into_any()
            })}
        </div>
    }
}

pub fn group_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_customers");
    let id = ctx.id.clone().unwrap_or_default();
    let detail = load_with(tenant.api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api.get::<CustomerGroup>(&format!("/customer_groups/{}", encode(&id)))
                    .await
            }
        }
    });
    let customers = load_with(tenant.api.clone(), |api| async move {
        api.get::<crate::api::Page<Customer>>("/customers?limit=25")
            .await
    });
    let catalogs = load_with(tenant.api.clone(), |api| async move {
        api::list::<crate::b2b::Catalog>(&api, "/catalogs").await
    });
    let customer = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let api = StoredValue::new(tenant.api.clone());
    let group_id = StoredValue::new(id);
    view! {
        <div class="stack page">
            <Header title=t("groups.detail")/>
            <Banner message=error/>
            {detail.view(Some(3), move |group: CustomerGroup| {
                let members = group.customer_ids.clone();
                view! {
                    <Card title=t("groups.details")>
                        <p>{group.name.clone()}</p>
                        <p>{group.description.clone().unwrap_or_default()}</p>
                    </Card>
                    <Card title=t("groups.members")>
                        {members.into_iter().map(|member| {
                            let member_id = member.clone();
                            view! {
                                <p>
                                    {member.clone()}
                                    {writable.then(|| view! {
                                        <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                            let api = api.get_value();
                                            let group = group_id.get_value();
                                            let member_id = member_id.clone();
                                            spawn_write(async move {
                                                match api.request::<serde_json::Value>("POST", "/customers/bulk_remove_from_groups", Some(json!({
                                                    "customer_ids": [member_id],
                                                    "customer_group_ids": [group]
                                                }))).await {
                                                    Ok(_) => detail.reload(),
                                                    Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                                                }
                                            });
                                        })
                    >
                        {t("groups.remove")}
                    </Button>
                                    })}
                                </p>
                            }
                        }).collect_view()}
                        {writable.then(|| view! {
                            <form class="stack" aria-label=t("groups.add") on:submit=move |event| {
                                event.prevent_default();
                                let customer_id = customer.get_untracked();
                                if customer_id.is_empty() { return; }
                                let api = api.get_value();
                                let group = group_id.get_value();
                                spawn_write(async move {
                                    match api.request::<serde_json::Value>("POST", "/customers/bulk_add_to_groups", Some(json!({
                                        "customer_ids": [customer_id],
                                        "customer_group_ids": [group]
                                    }))).await {
                                        Ok(_) => detail.reload(),
                                        Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                                    }
                                });
                            }>
                                <Select id="group-customer" label=t("groups.customer") value=customer blank=t("groups.choose_customer")
                                    options=Signal::derive(move || customers.state.get().and_then(Result::ok).map(|page| {
                                        page.data.into_iter().map(|c| (c.id, c.email)).collect()
                                    }).unwrap_or_default())/>
                                <Button submit=true>{t("groups.add")}</Button>
                            </form>
                        })}
                    </Card>
                    {catalogs.view(Some(1), {
                        let group_id = group.id.clone();
                        move |rows: Vec<crate::b2b::Catalog>| {
                            let assigned = rows
                                .into_iter()
                                .filter(|catalog| {
                                    catalog.assignments.iter().any(|assignment| {
                                        assignment.customer_group_id.as_deref() == Some(group_id.as_str())
                                    })
                                })
                                .map(|catalog| view! { <p>{catalog.name}</p> })
                                .collect_view();
                            view! { <Card title=t("groups.catalogs")>{assigned}</Card> }
                        }
                    })}
                }
            })}
        </div>
    }
}
