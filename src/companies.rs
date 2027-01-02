//! Company tree, members, tax identifiers, and exemption certificates.

use ecom_dashboard_core::{RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_location;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, encode};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{
    Banner, Card, Checkbox, EmptyState, Fields, Header, LinkButton, Select, error_for,
    field_errors, spawn_write, write_error,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Company {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub parent_id: Option<String>,
    pub root_id: String,
    pub depth: i32,
    pub po_number_required: bool,
    pub children_count: i32,
    pub legal_entity_id: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Member {
    pub id: String,
    pub customer_id: String,
    pub email: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Invitation {
    pub id: String,
    pub email: String,
    pub role: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaxIdentifier {
    pub id: String,
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Reason {
    pub id: String,
    pub name: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Certificate {
    pub id: String,
    pub tax_exemption_reason_id: String,
    pub certificate_number: String,
    pub status: String,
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

pub fn companies_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_customers");
    let list = load_with(tenant.api.clone(), |api| async move {
        api::list::<Company>(&api, "/companies").await
    });
    let creating = creating(writable);
    let here = tenant.href("companies");
    let create = {
        let href = format!("{here}?new");
        move || view! { <LinkButton href=href.clone() label=t("companies.create")/> }
    };
    let name = RwSignal::new(String::new());
    let parent = RwSignal::new(String::new());
    let po = RwSignal::new(false);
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
            <Header title=t("companies.title")>
                { { let create_header = create_header.clone(); move || (writable && !creating.get() && list.state.with(|s| matches!(s, Some(Ok(rows)) if !rows.is_empty()))).then(create_header.clone()) } }
            </Header>
            {move || creating.get().then(|| view! {
                <form class="eu-card stack" aria-label=t("companies.create") novalidate
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() { return; }
                        busy.set(true);
                        let api = api.get_value();
                        spawn_write(async move {
                            let parent_id = parent.get_untracked();
                            let mut body = json!({
                                "name": name.get_untracked(),
                                "po_number_required": po.get_untracked(),
                            });
                            if !parent_id.is_empty() {
                                body["parent_id"] = json!(parent_id);
                                body["kind"] = json!("division");
                            }
                            match api.request::<Company>("POST", "/companies", Some(body)).await {
                                Ok(company) => {
                                    busy.try_set(false);
                                    nav.with_value(|ctx| ctx.navigate(store.with_value(|s| {
                                        ecom_dashboard_core::store_href(s, &format!("companies/{}", encode(&company.id)))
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
                    <h2>{t("companies.create")}</h2>
                    <Banner message=error/>
                    <TextField id="company-name" label=t("companies.name") value=name required=true disabled=busy error=error_for(errors, "name")/>
                    <Select id="company-parent" label=t("companies.parent") value=parent blank=t("companies.no_parent")
                        options=Signal::derive(move || list.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|c| (c.id, c.name)).collect())/>
                    <Checkbox legend=t("companies.po") label=t("companies.po_required") value=po/>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| {
                            nav.with_value(|ctx| ctx.navigate(store.with_value(|s| ecom_dashboard_core::store_href(s, "companies"))));
                        })>{t("common.close_form")}</Button>
                        <Button submit=true loading=busy>{t("companies.create")}</Button>
                    </div>
                </form>
            })}
            {list.view(Some(4), move |rows: Vec<Company>| {
                if rows.is_empty() {
                    let create = create_empty.clone();
                    return view! {
                        <EmptyState heading=t("companies.empty") body=t("companies.empty_body")>
                            {move || (writable && !creating.get()).then(create.clone())}
                        </EmptyState>
                    }.into_any();
                }
                let count = rows.len();
                let body = rows.into_iter().map(|row| {
                    let link = store.with_value(|s| ecom_dashboard_core::store_href(s, &format!("companies/{}", encode(&row.id))));
                    let indent = "— ".repeat((row.depth.saturating_sub(1)) as usize);
                    view! {
                        <tr>
                            <td><a class="clamp" href=link>{format!("{}{}", indent, row.name)}</a></td>
                            <td>{row.kind}</td>
                            <td>{if row.po_number_required { t("companies.po_yes") } else { t("companies.po_no") }}</td>
                        </tr>
                    }
                }).collect_view();
                view! {
                    <p class="eu-label">{items(count)}</p>
                    <Table columns=vec![t("col.name"), t("companies.kind"), t("companies.po")]>{body}</Table>
                }.into_any()
            })}
        </div>
    }
}

pub fn company_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = tenant.permissions.can("write_customers");
    let id = ctx.id.clone().unwrap_or_default();
    let detail = load_with(tenant.api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api.get::<Company>(&format!("/companies/{}", encode(&id)))
                    .await
            }
        }
    });
    view! {
        <div class="stack page">
            {detail.view(Some(4), move |company: Company| {
                company_detail(
                    tenant.api.clone(),
                    tenant.api.store_id().to_owned(),
                    writable,
                    company,
                    detail,
                )
            })}
        </div>
    }
}

fn company_detail(
    api: StoreClient,
    store: String,
    writable: bool,
    company: Company,
    detail: crate::ui::Load<Company>,
) -> impl IntoView {
    let id = company.id.clone();
    let members = load_with(api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api::list::<Member>(&api, &format!("/companies/{}/members", encode(&id))).await
            }
        }
    });
    let invitations = load_with(api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api::list::<Invitation>(&api, &format!("/companies/{}/invitations", encode(&id)))
                    .await
            }
        }
    });
    let taxes = load_with(api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api::list::<TaxIdentifier>(
                    &api,
                    &format!("/companies/{}/tax_identifiers", encode(&id)),
                )
                .await
            }
        }
    });
    let certificates = load_with(api.clone(), {
        let id = id.clone();
        move |api| {
            let id = id.clone();
            async move {
                api::list::<Certificate>(
                    &api,
                    &format!("/companies/{}/tax_exemption_certificates", encode(&id)),
                )
                .await
            }
        }
    });
    let reasons = load_with(api.clone(), |api| async move {
        api::list::<Reason>(&api, "/tax_exemption_reasons").await
    });
    let customers = load_with(api.clone(), |api| async move {
        crate::customers::all_customers(&api).await
    });
    let children = load_with(api.clone(), |api| async move {
        api::list::<Company>(&api, "/companies").await
    });
    let po = RwSignal::new(company.po_number_required);
    let customer = RwSignal::new(String::new());
    let role = RwSignal::new("buyer".to_owned());
    let tax_kind = RwSignal::new(String::new());
    let tax_value = RwSignal::new(String::new());
    let cert_number = RwSignal::new(String::new());
    let cert_reason = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let notice = RwSignal::new(None::<String>);
    let api_store = StoredValue::new(api);
    let company_id = StoredValue::new(id.clone());
    let legal = company.kind == "company";
    view! {
        <Header title=t("companies.detail")/>
        <Banner message=error/>
        {move || notice.get().map(|text| view! { <p class="eu-label">{text}</p> })}
        <Card title=t("companies.details")>
            <p>{company.name.clone()}</p>
            <p>{t("companies.kind")} ": " {company.kind.clone()}</p>
            <p>{t("companies.depth")} ": " {company.depth.to_string()}</p>
            <Checkbox legend=t("companies.po") label=t("companies.po_required") value=po disabled=Signal::derive(move || !writable)/>
            {writable.then(|| view! {
                <Button on_click=Callback::new(move |_| {
                    let api = api_store.get_value();
                    let id = company_id.get_value();
                    spawn_write(async move {
                        match api.request::<Company>("PATCH", &format!("/companies/{}", encode(&id)), Some(json!({ "po_number_required": po.get_untracked() }))).await {
                            Ok(_) => { notice.set(Some(t("companies.saved").into())); detail.reload(); }
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                })
                    >
                        {t("companies.save")}
                    </Button>
            })}
        </Card>
        <Card title=t("companies.tree")>
            {children.view(Some(1), {
                let root = company.root_id.clone();
                let current = company.id.clone();
                move |rows: Vec<Company>| {
                    rows.into_iter().filter(|row| row.root_id == root).map(|row| {
                        let href = ecom_dashboard_core::store_href(
                            &store,
                            &format!("companies/{}", encode(&row.id)),
                        );
                        let mark = if row.id == current { " *" } else { "" };
                        view! { <p><a href=href>{format!("{}{}", row.name, mark)}</a> " · " {row.kind.clone()}</p> }
                    }).collect_view()
                }
            })}
        </Card>
        <Card title=t("companies.members")>
            {members.view(Some(2), move |rows: Vec<Member>| {
                rows.into_iter().map(|member| {
                    let member_id = member.id.clone();
                    let next_role = if member.role == "admin" { "buyer" } else { "admin" };
                    view! {
                        <p>
                            {member.email.clone()} " · " {member.role.clone()}
                            {writable.then(|| {
                                let member_id = member_id.clone();
                                let next_role = next_role.to_string();
                                view! {
                                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                        let api = api_store.get_value();
                                        let id = company_id.get_value();
                                        let member_id = member_id.clone();
                                        let next_role = next_role.clone();
                                        spawn_write(async move {
                                            let _ = api.request::<Member>("PATCH", &format!("/companies/{}/members/{}", encode(&id), encode(&member_id)), Some(json!({ "role": next_role }))).await;
                                            members.reload();
                                        });
                                    })
                    >
                        {t("companies.change_role")}
                    </Button>
                                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                        let api = api_store.get_value();
                                        let id = company_id.get_value();
                                        let member_id = member.id.clone();
                                        spawn_write(async move {
                                            let _ = api.request::<serde_json::Value>("DELETE", &format!("/companies/{}/members/{}", encode(&id), encode(&member_id)), None).await;
                                            members.reload();
                                        });
                                    })
                    >
                        {t("companies.remove_member")}
                    </Button>
                                }
                            })}
                        </p>
                    }
                }).collect_view()
            })}
            {invitations.view(Some(1), move |rows: Vec<Invitation>| {
                rows.into_iter().map(|invite| view! {
                    <p>{invite.email} " · " {invite.role} " · " {invite.status}</p>
                }).collect_view()
            })}
            {writable.then(|| view! {
                <form class="stack" aria-label=t("companies.add_member") on:submit=move |event| {
                    event.prevent_default();
                    let customer_id = customer.get_untracked();
                    if customer_id.is_empty() { return; }
                    let api = api_store.get_value();
                    let id = company_id.get_value();
                    spawn_write(async move {
                        match api.request::<serde_json::Value>("POST", &format!("/companies/{}/members", encode(&id)), Some(json!({
                            "customer_id": customer_id,
                            "role": role.get_untracked()
                        }))).await {
                            Ok(_) => { members.reload(); invitations.reload(); }
                            Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                        }
                    });
                }>
                    <Select id="company-customer" label=t("groups.customer") value=customer blank=t("groups.choose_customer")
                        options=Signal::derive(move || customers.state.get().and_then(Result::ok).map(|rows| {
                            rows.into_iter().map(|c| (c.id, c.email)).collect()
                        }).unwrap_or_default())/>
                    <Select id="company-role" label=t("companies.role") value=role blank=""
                        options=Signal::derive(|| vec![("admin".into(), t("companies.admin").into()), ("buyer".into(), t("companies.buyer").into())])/>
                    <Button submit=true>{t("companies.add_member")}</Button>
                </form>
            })}
        </Card>
        {legal.then(|| view! {
            <Card title=t("companies.tax_ids")>
                {taxes.view(Some(1), move |rows: Vec<TaxIdentifier>| {
                    rows.into_iter().map(|row| {
                        let tax_id = row.id.clone();
                        view! {
                            <p>
                                {row.kind} " " {row.value}
                                {writable.then(|| view! {
                                    <Button variant=ButtonVariant::Outline on_click=Callback::new(move |_| {
                                        let api = api_store.get_value();
                                        let id = company_id.get_value();
                                        let tax_id = tax_id.clone();
                                        spawn_write(async move {
                                            let _ = api.request::<serde_json::Value>("DELETE", &format!("/companies/{}/tax_identifiers/{}", encode(&id), encode(&tax_id)), None).await;
                                            taxes.reload();
                                        });
                                    })
                    >
                        {t("companies.remove_tax")}
                    </Button>
                                })}
                            </p>
                        }
                    }).collect_view()
                })}
                {writable.then(|| view! {
                    <form class="stack" aria-label=t("companies.add_tax") on:submit=move |event| {
                        event.prevent_default();
                        let api = api_store.get_value();
                        let id = company_id.get_value();
                        spawn_write(async move {
                            match api.request::<TaxIdentifier>("POST", &format!("/companies/{}/tax_identifiers", encode(&id)), Some(json!({
                                "kind": tax_kind.get_untracked(),
                                "value": tax_value.get_untracked()
                            }))).await {
                                Ok(_) => { tax_kind.set(String::new()); tax_value.set(String::new()); taxes.reload(); }
                                Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                            }
                        });
                    }>
                        <TextField id="tax-kind" label=t("companies.tax_kind") value=tax_kind/>
                        <TextField id="tax-value" label=t("companies.tax_value") value=tax_value/>
                        <Button submit=true>{t("companies.add_tax")}</Button>
                    </form>
                })}
            </Card>
            <Card title=t("companies.certificates")>
                {certificates.view(Some(1), move |rows: Vec<Certificate>| {
                    rows.into_iter().map(|row| view! {
                        <p>{row.certificate_number} " · " {row.status}</p>
                    }).collect_view()
                })}
                {writable.then(|| view! {
                    <form class="stack" aria-label=t("companies.add_certificate") on:submit=move |event| {
                        event.prevent_default();
                        let api = api_store.get_value();
                        let id = company_id.get_value();
                        spawn_write(async move {
                            let mut reason = cert_reason.get_untracked();
                            if reason.is_empty() {
                                match api.request::<Reason>("POST", "/tax_exemption_reasons", Some(json!({ "name": "Resale", "code": "RESALE" }))).await {
                                    Ok(created) => reason = created.id,
                                    Err(err) => {
                                        error.set(Some(write_error(&err, t("common.save_error"), &[])));
                                        return;
                                    }
                                }
                            }
                            match api.request::<Certificate>("POST", &format!("/companies/{}/tax_exemption_certificates", encode(&id)), Some(json!({
                                "tax_exemption_reason_id": reason,
                                "certificate_number": cert_number.get_untracked()
                            }))).await {
                                Ok(_) => { cert_number.set(String::new()); certificates.reload(); reasons.reload(); }
                                Err(err) => error.set(Some(write_error(&err, t("common.save_error"), &[]))),
                            }
                        });
                    }>
                        <Select id="cert-reason" label=t("companies.reason") value=cert_reason blank=t("companies.choose_reason")
                            options=Signal::derive(move || reasons.state.get().and_then(Result::ok).unwrap_or_default().into_iter().map(|r| (r.id, r.name)).collect())/>
                        <TextField id="cert-number" label=t("companies.certificate_number") value=cert_number/>
                        <Button submit=true>{t("companies.add_certificate")}</Button>
                    </form>
                })}
            </Card>
        })}
    }
}
