use crate::ui::spawn_write;
use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, MoneyText, Table};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, Call, Context};
use crate::locale::{items, t};
use crate::products::{load_with, tenant};
use crate::ui::{Badge, Banner, Card, CopyButton, Copyable, EmptyState, Header, date, write_error};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Order {
    pub id: String,
    pub number: String,
    pub status: String,
    pub payment_status: String,
    pub fulfillment_status: Option<String>,
    pub email: Option<String>,
    pub currency: String,
    pub item_total: String,
    pub delivery_total: String,
    pub discount_total: String,
    pub additional_tax_total: String,
    pub total: String,
    pub total_quantity: i32,
    pub completed_at: Option<String>,
    pub canceled_at: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub items: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Line {
    pub quantity: i32,
    pub price: String,
    pub amount: String,
    pub name: String,
    pub sku: Option<String>,
    #[serde(default)]
    pub options_text: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Payment {
    pub status: String,
    pub amount: String,
    pub currency: String,
    #[serde(default)]
    pub outcome_unknown: bool,
    pub payment_method: Method,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Method {
    pub name: String,
}

pub fn is_zero(amount: &str) -> bool {
    amount.chars().all(|c| matches!(c, '0' | '.' | '-'))
}

impl Order {
    pub fn can_cancel(&self, permissions: &Permissions) -> bool {
        permissions.can("write_orders")
            && self.status == "placed"
            && matches!(
                self.fulfillment_status.as_deref(),
                None | Some("unfulfilled")
            )
    }

    pub fn is_draft(&self) -> bool {
        self.status == "draft"
    }

    /// Totals in display order, leaving out zero discounts and taxes.
    pub fn totals(&self) -> Vec<(&'static str, String)> {
        let mut rows = vec![(t("order.subtotal"), self.item_total.clone())];
        for (label, amount) in [
            (t("order.discount"), &self.discount_total),
            (t("order.delivery"), &self.delivery_total),
            (t("order.tax"), &self.additional_tax_total),
        ] {
            if !is_zero(amount) {
                rows.push((label, amount.clone()));
            }
        }
        rows
    }
}

impl Payment {
    pub fn method(&self) -> String {
        match self.payment_method.name.trim() {
            "" | "offline" => t("payment.pay_later").into(),
            name => name.into(),
        }
    }

    pub fn state(&self) -> String {
        if self.outcome_unknown {
            "outcome_unknown".into()
        } else {
            self.status.clone()
        }
    }
}

/// The notice for a payment that has not settled.
pub fn payment_notice(state: &str) -> Option<&'static str> {
    match state {
        "outcome_unknown" => Some(t("payment.unknown")),
        "processing" => Some(t("payment.processing")),
        _ => None,
    }
}

pub async fn orders(api: &StoreClient) -> Result<Vec<Order>, ClientError> {
    api::list(api, "/orders").await
}

/// The order's payments, or `None` without calling the API when the caller cannot read them.
pub async fn payments(
    api: &StoreClient,
    permissions: &Permissions,
    id: &str,
) -> Result<Option<Vec<Payment>>, ClientError> {
    if !permissions.can("read_payments") {
        return Ok(None);
    }
    api::list(api, &format!("/orders/{id}/payments"))
        .await
        .map(Some)
}

pub async fn cancel(api: &StoreClient, id: &str) -> Result<Order, ClientError> {
    Call::new("POST", format!("/orders/{id}/cancel"), Some(json!({})))
        .send(api)
        .await
}

pub fn order_rows(
    rows: Vec<Order>,
    href: &dyn Fn(&str) -> String,
    context: &Context,
) -> impl IntoView + use<> {
    let columns = vec![
        t("order.number"),
        t("order.completed"),
        t("order.email"),
        t("order.payment"),
        t("order.total"),
    ];
    let body = rows
        .into_iter()
        .map(|order| {
            let link = href(&format!("orders/{}", order.id));
            let completed = match &order.completed_at {
                Some(at) if !order.is_draft() => date(at, &context.timezone),
                _ => t("order.draft").into(),
            };
            view! {
                <tr>
                    <td>
                        <span class="actions start nowrap">
                            <a href=link>{order.number.clone()}</a>
                            {(order.status != "placed").then(|| view! { <Badge status=order.status.clone()/> })}
                        </span>
                    </td>
                    <td><span class="eu-label">{completed}</span></td>
                    <td>{order.email.clone().unwrap_or_default()}</td>
                    <td><Badge status=order.payment_status.clone()/></td>
                    <td><MoneyText amount=order.total.clone() currency=order.currency.clone()/></td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=columns>{body}</Table> }
}

pub fn orders_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let list = load_with(tenant.api.clone(), |api| async move {
        let context = api::context(&api).await?;
        Ok((context, orders(&api).await?))
    });
    let tenant = StoredValue::new(tenant);
    view! {
        <div class="stack page">
            <Header title=t("orders.title")/>
            {list.view(Some(5), move |(context, rows): (Context, Vec<Order>)| {
                if rows.is_empty() {
                    return view! { <EmptyState heading=t("orders.empty") body=t("orders.empty_body")/> }.into_any();
                }
                let count = items(rows.len());
                let href = move |path: &str| tenant.with_value(|t| t.href(path));
                view! {
                    <p class="eu-label">{count}</p>
                    {order_rows(rows, &href, &context)}
                }
                .into_any()
            })}
        </div>
    }
}

pub fn order_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let id = ctx.id.clone().unwrap_or_default();
    let detail = {
        let id = id.clone();
        load_with(tenant.api.clone(), move |api| {
            let id = id.clone();
            async move {
                let context = api::context(&api).await?;
                let order = api.get::<Order>(&format!("/orders/{id}")).await?;
                Ok((context, order))
            }
        })
    };
    let readable = tenant.permissions.can("read_payments");
    let paid = readable.then(|| {
        let permissions = tenant.permissions.clone();
        let id = id.clone();
        load_with(tenant.api.clone(), move |api| {
            let permissions = permissions.clone();
            let id = id.clone();
            async move { Ok(payments(&api, &permissions, &id).await?.unwrap_or_default()) }
        })
    });
    let busy = RwSignal::new(false);
    let confirm = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let back = tenant.href("orders");
    let permissions = tenant.permissions.clone();
    let on_cancel = {
        let api = StoredValue::new(tenant.api.clone());
        let id = StoredValue::new(id);
        Callback::new(move |()| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            error.set(None);
            let (api, id) = (api.get_value(), id.get_value());
            spawn_write(async move {
                let result = cancel(&api, &id).await;
                if busy.is_disposed() {
                    return;
                }
                busy.set(false);
                match result {
                    Ok(order) => {
                        detail.state.update(|state| {
                            if let Some(Ok((_, current))) = state {
                                *current = order;
                            }
                        });
                        if let Some(paid) = paid {
                            paid.reload();
                        }
                    }
                    Err(err) => error.set(Some(write_error(&err, t("order.cancel_error"), &[]))),
                }
            });
        })
    };
    view! {
        <div class="stack page">
            <a href=back class="back">{t("order.back")}</a>
            <Banner message=error/>
            {detail.view(None, move |(context, order): (Context, Order)| {
                let cancelable = order.can_cancel(&permissions);
                let currency = order.currency.clone();
                let money = move |amount: String| view! { <MoneyText amount=amount currency=currency.clone()/> };
                let when = match (&order.completed_at, &order.canceled_at) {
                    (_, Some(at)) => format!("{} {}", t("order.canceled_at"), date(at, &context.timezone)),
                    (Some(at), None) => format!("{} {}", t("order.placed_at"), date(at, &context.timezone)),
                    (None, None) => format!("{} {}", t("order.started_at"), date(&order.created_at, &context.timezone)),
                };
                let unsettled = payment_notice(&order.payment_status);
                let rows = order.totals().into_iter().map(|(label, amount)| view! {
                    <div><dt>{label}</dt><dd>{money(amount)}</dd></div>
                }).collect_view();
                let lines = order.items.clone().into_iter().map(|line| view! {
                    <tr>
                        <td class="wrap">
                            <div class="line">
                                <strong>{line.name}</strong>
                                {(!line.options_text.is_empty()).then(|| view! { <span class="eu-label">{line.options_text}</span> })}
                                {line.sku.map(|sku| view! { <Copyable value=sku label=t("product.copy_sku")/> })}
                            </div>
                        </td>
                        <td>{money(line.price)}</td>
                        <td>{line.quantity}</td>
                        <td>{money(line.amount)}</td>
                    </tr>
                }).collect_view();
                let count = items(order.total_quantity.max(0) as usize);
                view! {
                    <header class="page-header top">
                        <div class="stack tight">
                            <div class="order-number"><h1 class="identifier" aria-label=format!("{} {}", t("order.heading"), order.number) title=order.number.clone()>{order.number.clone()}</h1><CopyButton value=order.number.clone() label=t("order.copy")/></div>
                            <div class="actions start">
                                <Badge status=order.status.clone()/>
                                {let status = order.payment_status.clone(); move || {
                                    let state = paid
                                        .and_then(|paid| paid.state.with(|s| s.as_ref().and_then(|r| r.as_ref().ok()).and_then(|list| list.iter().map(Payment::state).find(|s| payment_notice(s).is_some()))))
                                        .unwrap_or_else(|| status.clone());
                                    view! { <Badge status=state/> }
                                }}
                                {order.fulfillment_status.clone().map(|status| view! { <Badge status=status/> })}
                            </div>
                            <p class="eu-label">{when}</p>
                            {order.email.clone().map(|email| view! { <p class="breakable">{email}</p> })}
                        </div>
                        {cancelable.then(|| view! {
                            <div class="actions">
                                <Button variant=ButtonVariant::Destructive loading=busy on_click=Callback::new(move |_| confirm.set(true))>
                                    {t("order.cancel")}
                                </Button>
                            </div>
                        })}
                    </header>
                    <Card title=t("order.items")>
                        <p class="eu-label">{count}</p>
                        <Table columns=vec![t("order.item"), t("col.price"), t("order.quantity"), t("order.amount")]>{lines}</Table>
                    </Card>
                    <div class="pair wide">
                        <Card title=t("order.totals")>
                            <dl class="totals">
                                {rows}
                                <div class="sum"><dt>{t("order.total")}</dt><dd>{money(order.total.clone())}</dd></div>
                            </dl>
                        </Card>
                        {paid.map(|paid| {
                            let status = order.payment_status.clone();
                            view! {
                                <Card title=t("payment.title")>
                                    {paid.view(None, move |list: Vec<Payment>| payment_list(list, &status, unsettled))}
                                </Card>
                            }
                        })}
                    </div>
                }
            })}
            <ConfirmDialog
                open=confirm
                title=t("order.cancel")
                message=t("order.cancel_confirm")
                confirm_label=t("order.cancel")
                dismiss_label=t("order.keep")
                destructive=true
                on_confirm=on_cancel
            />
        </div>
    }
}

pub fn payment_list(list: Vec<Payment>, status: &str, unsettled: Option<&'static str>) -> AnyView {
    if list.is_empty() {
        return view! {
            <p><Badge status=status.to_owned()/></p>
            <p class="muted">{t("payment.none")}</p>
            {unsettled.map(|notice| view! { <p class="banner" role="status">{notice}</p> })}
        }
        .into_any();
    }
    list.into_iter()
        .map(|payment| {
            let state = payment.state();
            let notice = payment_notice(&state);
            let method = payment.method();
            let offline = method == t("payment.pay_later") && state == "pending";
            view! {
                <div class="stack tight">
                    <div class="spread">
                        <strong>{method}</strong>
                        <MoneyText amount=payment.amount currency=payment.currency/>
                    </div>
                    <p><Badge status=state/></p>
                    {offline.then(|| view! { <p class="eu-label">{t("payment.awaiting")}</p> })}
                    {notice.map(|notice| view! { <p class="banner" role="status">{notice}</p> })}
                </div>
            }
        })
        .collect_view()
        .into_any()
}
