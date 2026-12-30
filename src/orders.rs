use crate::ui::spawn_write;
use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, MoneyText, Table, TextField, format_money};
use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, Call, Context, Page, Retries, encode, optional};
use crate::customers::{Customer, orders_path};
use crate::inventory::{SEARCH, focus_later, invalid, saved, variant_label, whole};
use crate::locale::{items, t};
use crate::product_form::is_price;
use crate::products::{load_with, tenant};
use crate::settings_delivery::type_label;
use crate::ui::{
    Adjustments, Badge, Banner, Card, Checkbox, Choices, CopyButton, Copyable, EmptyState, Fields,
    Header, Load, Select, Totals, date, error_for, field_errors, known_error, write_error,
};

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Order {
    pub id: String,
    pub number: String,
    pub status: String,
    pub payment_status: String,
    pub fulfillment_status: Option<String>,
    pub email: Option<String>,
    #[serde(default)]
    pub customer_id: Option<String>,
    pub currency: String,
    pub item_total: String,
    pub delivery_total: String,
    pub total: String,
    #[serde(flatten)]
    pub adjustments: Adjustments,
    pub total_quantity: i32,
    pub completed_at: Option<String>,
    pub canceled_at: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub items: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Line {
    #[serde(default)]
    pub id: String,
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
    pub id: String,
    pub status: String,
    pub amount: String,
    pub currency: String,
    #[serde(default)]
    pub outcome_unknown: bool,
    pub payment_method: Method,
    #[serde(default)]
    pub can_capture: bool,
    #[serde(default)]
    pub can_void: bool,
    #[serde(default)]
    pub refundable_amount: String,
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
                None | Some("unfulfilled" | "backorder")
            )
    }

    pub fn is_draft(&self) -> bool {
        self.status == "draft"
    }

    /// The typed totals of this order.
    pub fn totals(&self) -> Totals {
        Totals::new(
            &self.currency,
            &self.item_total,
            &self.delivery_total,
            &self.total,
            &self.adjustments,
        )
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

    /// The actions the kernel allows on this payment that the caller may take.
    pub fn actions(&self, permissions: &Permissions) -> Vec<PaymentAction> {
        if self.outcome_unknown {
            return Vec::new();
        }
        let writer = permissions.can("write_payments");
        [
            (PaymentAction::Capture, writer && self.can_capture),
            (
                PaymentAction::Refund,
                permissions.can("write_refunds")
                    && is_price(&self.refundable_amount)
                    && !is_zero(&self.refundable_amount),
            ),
            (PaymentAction::Void, writer && self.can_void),
        ]
        .into_iter()
        .filter_map(|(action, allowed)| allowed.then_some(action))
        .collect()
    }

    fn money(&self, amount: &str) -> String {
        format_money(amount, &self.currency)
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
    let api = StoredValue::new(tenant.api.clone());
    let order_id = StoredValue::new(id.clone());
    let returned = tenant.permissions.can("read_refunds").then(|| {
        let permissions = tenant.permissions.clone();
        let id = id.clone();
        load_with(tenant.api.clone(), move |api| {
            let permissions = permissions.clone();
            let id = id.clone();
            async move { Ok(refunds(&api, &permissions, &id).await?.unwrap_or_default()) }
        })
    });
    let panel = RwSignal::new(None);
    let downloads = Downloads {
        api,
        paying: panel,
        order: order_id,
        detail,
        list: {
            let id = id.clone();
            load_with(tenant.api.clone(), move |api| {
                let path = downloads_path(&id);
                async move { api::list::<Download>(&api, &path).await }
            })
        },
        shipped: None,
        writable: tenant.permissions.can("write_orders"),
        busy,
        doing: RwSignal::new(None),
        order_error: error,
        error: RwSignal::new(None),
        notice: RwSignal::new(None),
    };
    let mut billing = paid.map(|list| Billing {
        refunds: returned,
        balance: {
            let path = format!("/orders/{}/payments", encode(&id));
            let api = tenant.api.clone();
            Load::new(move || {
                let (api, path) = (api.clone(), path.clone());
                let wanted = matches!(panel.get_untracked(), Some((PaymentAction::Refund, _)));
                async move {
                    if !wanted {
                        return Ok(Vec::new());
                    }
                    api::list::<Payment>(&api, &path).await
                }
            })
        },
        api,
        order: order_id,
        detail,
        list,
        permissions: StoredValue::new(tenant.permissions.clone()),
        busy,
        doing: RwSignal::new(None),
        panel,
        form: AmountForm::new(),
        retries: Retries::new(),
        order_error: error,
        error: RwSignal::new(None),
        notice: RwSignal::new(None),
        others: None,
        downloads,
    });
    let shipping = tenant.permissions.can("read_fulfillments").then(|| {
        let permissions = tenant.permissions.clone();
        let writable = permissions.can("write_fulfillments");
        let list = load_with(tenant.api.clone(), move |api| {
            let permissions = permissions.clone();
            let id = id.clone();
            async move {
                Ok(fulfillments(&api, &permissions, &id)
                    .await?
                    .unwrap_or_default())
            }
        });
        Shipping {
            api,
            order: order_id,
            detail,
            list,
            writable,
            busy,
            doing: RwSignal::new(None),
            panel: RwSignal::new(None),
            order_error: error,
            error: RwSignal::new(None),
            notice: RwSignal::new(None),
            billing,
            downloads,
        }
    });
    if let (Some(billing), Some(shipping)) = (billing.as_mut(), shipping) {
        billing.others = Some((shipping.error, shipping.notice, shipping.panel));
    }
    let downloads = Downloads {
        shipped: shipping.map(|s| (s.list, s.panel)),
        ..downloads
    };
    if let Some(billing) = billing.as_mut() {
        billing.downloads = downloads;
    }
    let billing = billing;
    let returns = tenant.permissions.can("read_orders").then(|| {
        let id = order_id.get_value();
        Returns {
            api,
            order: order_id,
            detail,
            list: load_with(tenant.api.clone(), move |api| {
                let id = id.clone();
                async move { api::list::<OrderReturn>(&api, &returns_path(&id)).await }
            }),
            shipped: shipping.map(|s| s.list),
            permissions: StoredValue::new(tenant.permissions.clone()),
            writable: tenant.permissions.can("write_orders"),
            reads_items: tenant.permissions.can("read_fulfillments"),
            busy,
            panel: RwSignal::new(None),
            retries: Retries::new(),
            error: RwSignal::new(None),
            notice: RwSignal::new(None),
            poll_done: RwSignal::new(false),
            polling: StoredValue::new(false),
            refunds: returned,
            payments: paid,
        }
    });
    let back = tenant.href("orders");
    let permissions = tenant.permissions.clone();
    let on_cancel = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        if let Some(shipping) = shipping {
            shipping.error.set(None);
            shipping.notice.set(None);
        }
        if let Some(billing) = billing {
            billing.clear();
        }
        downloads.clear();
        let (api, id) = (api.get_value(), order_id.get_value());
        spawn_write(async move {
            let result = cancel(&api, &id).await;
            let refused = result
                .as_ref()
                .err()
                .is_some_and(|err| err.code() == "not_cancellable");
            let fresh = if refused {
                api.get::<Order>(&format!("/orders/{id}")).await.ok()
            } else {
                None
            };
            let path = |list: &str| format!("/orders/{}/{list}", encode(&id));
            let shipped = if shipping.is_some() && (result.is_ok() || refused) {
                Some(api::list::<Fulfillment>(&api, &path("fulfillments")).await)
            } else {
                None
            };
            let (paid_now, refunded) = if result.is_ok() {
                (
                    match billing {
                        Some(_) => Some(api::list::<Payment>(&api, &path("payments")).await),
                        None => None,
                    },
                    match returned {
                        Some(_) => Some(api::list::<Refund>(&api, &path("refunds")).await),
                        None => None,
                    },
                )
            } else {
                (None, None)
            };
            let links = if result.is_ok() || refused {
                Some(downloads.fetch(&api, &id).await)
            } else {
                None
            };
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            if let Some(links) = links {
                downloads.show(links);
            }
            if let (Some(shipping), Some(shipped)) = (shipping, shipped) {
                shipping.panel.set(None);
                shipping.list.replace(shipped);
            }
            match result {
                Ok(order) => {
                    show_order(detail, Ok(order));
                    if let (Some(billing), Some(paid_now)) = (billing, paid_now) {
                        billing.panel.set(None);
                        billing.list.replace(paid_now);
                    }
                    if let (Some(returned), Some(refunded)) = (returned, refunded) {
                        returned.replace(refunded);
                    }
                }
                Err(err) if refused => {
                    let message = cancel_refusal(fresh.as_ref(), &err);
                    if let Some(order) = fresh {
                        show_order(detail, Ok(order));
                    }
                    error.set(Some(message));
                }
                Err(err) => error.set(Some(write_error(&err, t("order.cancel_error"), &[]))),
            }
        });
    });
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
                let totals = order.totals().view();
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
                let placed = order.status == "placed";
                let shipped = move || shipping.is_some_and(|s| s.list.state.with(|l| {
                    matches!(l, Some(Ok(list)) if list.iter().any(Fulfillment::shipped))
                }));
                let card = shipping.map(|s| s.card(placed, order.items.clone(), context.timezone.clone()));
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
                        <div class="actions">
                            {(cancelable).then(|| move || (!shipped()).then(|| view! {
                                <Button variant=ButtonVariant::Destructive disabled=busy on_click=Callback::new(move |_| confirm.set(true))>
                                    {t("order.cancel")}
                                </Button>
                            }))}
                            {shipping.filter(|s| placed && s.writable).map(|s| s.header_action())}
                        </div>
                    </header>
                    <Card title=t("order.items")>
                        <p class="eu-label">{count}</p>
                        <Table columns=vec![t("order.item"), t("col.price"), t("order.quantity"), t("order.amount")]>{lines}</Table>
                    </Card>
                    {card}
                    {downloads.card(context.timezone.clone())}
                    <div class="pair wide">
                        <Card title=t("order.totals")>{totals}</Card>
                        {billing.map(|billing| billing.card(order.payment_status.clone(), unsettled))}
                    </div>
                    {returned.map(|list| {
                        let timezone = context.timezone.clone();
                        view! {
                            <Card title=t("refund.title")>
                                {list.view_as(Some(3), t("refund.loading"), t("refund.error"), move |rows: Vec<Refund>| {
                                    if rows.is_empty() {
                                        return view! { <EmptyState heading=t("refund.empty") body=t("refund.empty_body")/> }.into_any();
                                    }
                                    refund_rows(rows, &timezone).into_any()
                                })}
                            </Card>
                        }
                    })}
                    {returns.map(|returns| returns.card(order.clone(), order.items.clone()))}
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

/// Shows a newer order, or the load error when it could not be read.
pub fn show_order(detail: Load<(Context, Order)>, order: Result<Order, ClientError>) {
    let context = detail
        .state
        .try_with_untracked(|s| match s {
            Some(Ok((context, _))) => Some(context.clone()),
            _ => None,
        })
        .flatten();
    if let Some(context) = context {
        detail.replace(order.map(|order| (context, order)));
    }
}

/// Reads an order after a change, trying once more when the first read fails.
pub async fn reread_order(api: &StoreClient, id: &str) -> Result<Order, ClientError> {
    let path = format!("/orders/{id}");
    match api.get::<Order>(&path).await {
        Ok(order) => Ok(order),
        Err(_) => api.get::<Order>(&path).await,
    }
}

/// Reloads the order and `lists` while `busy` holds every control on the page,
/// so no newer write or typed input can be lost when the answers arrive.
pub async fn resync(
    api: &StoreClient,
    id: &str,
    busy: RwSignal<bool>,
    detail: Load<(Context, Order)>,
    lists: impl Future<Output = impl FnOnce()>,
) {
    busy.set(true);
    let show = lists.await;
    let order = reread_order(api, id).await;
    if busy.is_disposed() {
        return;
    }
    busy.set(false);
    show();
    show_order(detail, order);
}

/// Why the kernel refused to cancel an order, judged from its current state.
pub fn cancel_refusal(now: Option<&Order>, err: &ClientError) -> String {
    match now {
        Some(order) if order.status == "placed" => t("order.cancel_shipped").into(),
        Some(_) => t("order.cancel_closed").into(),
        None => write_error(err, t("order.cancel_error"), &[]),
    }
}

pub fn payment_list(list: Vec<Payment>, status: &str, unsettled: Option<&'static str>) -> AnyView {
    payments_with(list, status, unsettled, |_| ().into_any())
}

fn payments_with(
    list: Vec<Payment>,
    status: &str,
    unsettled: Option<&'static str>,
    actions: impl Fn(&Payment) -> AnyView,
) -> AnyView {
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
            let actions = actions(&payment);
            view! {
                <div class="stack tight">
                    <div class="spread">
                        <strong>{method}</strong>
                        <MoneyText amount=payment.amount currency=payment.currency/>
                    </div>
                    <p><Badge status=state/></p>
                    {offline.then(|| view! { <p class="eu-label">{t("payment.awaiting")}</p> })}
                    {notice.map(|notice| view! { <p class="banner" role="status">{notice}</p> })}
                    {actions}
                </div>
            }
        })
        .collect_view()
        .into_any()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Fulfillment {
    pub id: String,
    pub number: String,
    pub status: String,
    pub fulfillment_type: String,
    pub stock_location_name: Option<String>,
    pub delivery_method_name: Option<String>,
    pub tracking_number: Option<String>,
    pub carrier: Option<String>,
    pub items: Vec<FulfillmentItem>,
    pub fulfilled_at: Option<String>,
    pub delivered_at: Option<String>,
    pub canceled_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FulfillmentItem {
    #[serde(default)]
    pub id: String,
    pub line_item_id: String,
    pub name: String,
    pub quantity: i32,
    pub status: String,
}

/// The units of one order line in a fulfillment.
#[derive(Debug, Clone, PartialEq)]
pub struct Units {
    pub line_item_id: String,
    pub name: String,
    pub quantity: i32,
    pub backordered: bool,
}

impl Fulfillment {
    pub fn open(&self) -> bool {
        self.status == "unfulfilled"
    }

    pub fn shipped(&self) -> bool {
        matches!(self.status.as_str(), "fulfilled" | "delivered")
    }

    pub fn tracked(&self) -> bool {
        self.fulfillment_type == "shipping"
    }

    /// The label of the action that fulfills this block.
    pub fn action(&self) -> &'static str {
        match self.fulfillment_type.as_str() {
            "pickup" => t("fulfillment.ready"),
            "digital" => t("fulfillment.downloads"),
            _ => t("fulfillment.fulfill"),
        }
    }

    /// One entry per order line, since the kernel takes one quantity per line.
    pub fn units(&self, lines: &[Line]) -> Vec<Units> {
        let mut out: Vec<Units> = Vec::new();
        for item in &self.items {
            let backordered = item.status == "backordered";
            if let Some(seen) = out.iter_mut().find(|u| u.line_item_id == item.line_item_id) {
                seen.quantity = seen.quantity.saturating_add(item.quantity);
                seen.backordered |= backordered;
                continue;
            }
            let options = lines
                .iter()
                .find(|l| l.id == item.line_item_id)
                .map_or("", |l| l.options_text.as_str());
            out.push(Units {
                line_item_id: item.line_item_id.clone(),
                name: variant_label(&item.name, options),
                quantity: item.quantity,
                backordered,
            });
        }
        out
    }
}

/// The order's fulfillments, or `None` without calling the API when the caller cannot read them.
pub async fn fulfillments(
    api: &StoreClient,
    permissions: &Permissions,
    id: &str,
) -> Result<Option<Vec<Fulfillment>>, ClientError> {
    if !permissions.can("read_fulfillments") {
        return Ok(None);
    }
    api::list(api, &format!("/orders/{}/fulfillments", encode(id)))
        .await
        .map(Some)
}

pub fn fulfillment_path(order: &str, id: &str, action: &str) -> String {
    format!(
        "/orders/{}/fulfillments/{}{action}",
        encode(order),
        encode(id)
    )
}

pub fn fulfillment_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("order_not_paid", t("error.order_not_paid")),
        ("backordered_units", t("error.backordered_units")),
        ("insufficient_stock", t("error.fulfillment_stock")),
        ("dispatch_in_progress", t("error.dispatch_in_progress")),
        ("order_not_placed", t("error.order_not_placed")),
        ("cannot_fulfill", t("error.fulfillment_changed")),
        ("not_in_fulfillment", t("error.fulfillment_changed")),
        ("insufficient_quantity", t("error.fulfillment_changed")),
        ("not_cancellable", t("error.fulfillment_changed")),
        ("invalid_transition", t("error.fulfillment_changed")),
        ("not_editable", t("error.fulfillment_changed")),
        ("not_found", t("error.fulfillment_changed")),
    ];
    known_error(err, &known, banner, shown)
}

/// Whether a refusal means the fulfillment on screen is out of date.
pub fn stale(err: &ClientError) -> bool {
    matches!(
        err.code(),
        "order_not_placed"
            | "cannot_fulfill"
            | "not_in_fulfillment"
            | "insufficient_quantity"
            | "not_cancellable"
            | "invalid_transition"
            | "not_editable"
            | "not_found"
    )
}

#[derive(Clone, Copy, Default)]
pub struct Tracking {
    pub number: RwSignal<String>,
    pub carrier: RwSignal<String>,
}

impl Tracking {
    fn new(f: &Fulfillment) -> Self {
        Self {
            number: RwSignal::new(f.tracking_number.clone().unwrap_or_default()),
            carrier: RwSignal::new(f.carrier.clone().unwrap_or_default()),
        }
    }

    fn read(self, required: bool, found: &mut Fields) -> (Option<String>, Option<String>) {
        let number = optional(&self.number.get_untracked()).map(str::to_owned);
        let carrier = optional(&self.carrier.get_untracked()).map(str::to_owned);
        if number.is_none() && (required || carrier.is_some()) {
            found.insert(
                "tracking_number".into(),
                t("fulfillment.tracking_required").into(),
            );
        }
        for (field, value) in [("tracking_number", &number), ("carrier", &carrier)] {
            if value
                .as_ref()
                .is_some_and(|v| v.chars().count() > 255 || v.chars().any(char::is_control))
            {
                found.insert(field.into(), t("fulfillment.tracking_invalid").into());
            }
        }
        (number, carrier)
    }

    fn fields(
        self,
        errors: RwSignal<Fields>,
        busy: RwSignal<bool>,
        required: bool,
    ) -> impl IntoView {
        let label = move || {
            if required || self.carrier.with(|c| optional(c).is_some()) {
                t("fulfillment.tracking_number")
            } else {
                t("fulfillment.tracking_optional")
            }
        };
        view! {
            <div class="pair">
                <TextField id="tracking-number" label=label value=self.number disabled=busy error=error_for(errors, "tracking_number")/>
                <TextField id="carrier" label=t("fulfillment.carrier_optional") value=self.carrier disabled=busy error=error_for(errors, "carrier")/>
            </div>
        }
    }
}

const TRACKING: [&str; 2] = ["tracking_number", "carrier"];

#[derive(Clone, Copy)]
pub struct FulfillForm {
    pub lines: StoredValue<Vec<(Units, RwSignal<String>)>>,
    pub tracking: Tracking,
    pub notify: RwSignal<bool>,
    pub tracked: bool,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl FulfillForm {
    pub fn new(f: &Fulfillment, lines: &[Line]) -> Self {
        let lines = f
            .units(lines)
            .into_iter()
            .map(|u| {
                let all = RwSignal::new(u.quantity.to_string());
                (u, all)
            })
            .collect();
        Self {
            lines: StoredValue::new(lines),
            tracking: Tracking::new(f),
            notify: RwSignal::new(true),
            tracked: f.tracked(),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn call(self, order: &str, id: &str) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let mut items = Vec::new();
        let mut total = 0i64;
        for (units, value) in self.lines.get_value() {
            match whole(&value.get_untracked()).filter(|n| (0..=units.quantity).contains(n)) {
                Some(n) => {
                    total += i64::from(n);
                    items.push(json!({ "line_item_id": units.line_item_id, "quantity": n }));
                }
                None => {
                    let range = t("fulfillment.quantity_invalid")
                        .replace("{max}", &units.quantity.to_string());
                    found.insert(units.line_item_id, range);
                }
            }
        }
        let (number, carrier) = if self.tracked {
            self.tracking.read(false, &mut found)
        } else {
            (None, None)
        };
        if invalid(
            self.errors,
            self.error,
            found,
            t("fulfillment.fulfill_error"),
        ) {
            return None;
        }
        if total == 0 {
            self.error.set(Some(t("fulfillment.nothing").into()));
            return None;
        }
        let body = json!({
            "items": items,
            "tracking_number": number,
            "carrier": carrier,
            "notify_customer": self.notify.get_untracked(),
        });
        Some(Call::new(
            "POST",
            fulfillment_path(order, id, "/fulfill"),
            Some(body),
        ))
    }
}

#[derive(Clone, Copy)]
pub struct TrackingForm {
    pub tracking: Tracking,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl TrackingForm {
    pub fn new(f: &Fulfillment) -> Self {
        Self {
            tracking: Tracking::new(f),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn call(self, order: &str, id: &str) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut found = Fields::new();
        let (number, carrier) = self.tracking.read(true, &mut found);
        if invalid(
            self.errors,
            self.error,
            found,
            t("fulfillment.tracking_error"),
        ) {
            return None;
        }
        let body = json!({ "tracking_number": number, "carrier": carrier });
        Some(Call::new(
            "PATCH",
            fulfillment_path(order, id, ""),
            Some(body),
        ))
    }
}

/// The read-only contents of a fulfillment block.
pub fn fulfillment_summary(
    f: &Fulfillment,
    lines: &[Line],
    timezone: &str,
    table: Signal<bool>,
) -> impl IntoView + use<> {
    let mut facts = vec![(t("delivery.type"), type_label(&f.fulfillment_type))];
    facts.push((
        t("stock.location"),
        f.stock_location_name
            .clone()
            .unwrap_or_else(|| t("options.none").into()),
    ));
    if let Some(method) = &f.delivery_method_name {
        facts.push((t("delivery.method_record"), method.clone()));
    }
    if let Some(carrier) = &f.carrier {
        facts.push((t("fulfillment.carrier"), carrier.clone()));
    }
    for (label, at) in [
        (t("fulfillment.fulfilled_at"), &f.fulfilled_at),
        (t("fulfillment.delivered_at"), &f.delivered_at),
        (t("order.canceled_at"), &f.canceled_at),
    ] {
        if let Some(at) = at {
            facts.push((label, date(at, timezone)));
        }
    }
    let rows = f
        .units(lines)
        .into_iter()
        .map(|u| {
            view! {
                <div>
                    <dt class="line">
                        <strong>{u.name}</strong>
                        {u.backordered.then(|| view! { <span class="eu-label">{t("fulfillment.backordered")}</span> })}
                    </dt>
                    <dd class="num">{format!("{} {}", t("order.quantity"), u.quantity)}</dd>
                </div>
            }
        })
        .collect_view();
    view! {
        <div class="actions start">
            <strong>{f.number.clone()}</strong>
            <Badge status=f.status.clone()/>
        </div>
        <div class="checks">
            {facts.into_iter().map(|(label, value)| view! {
                <div class="line"><span class="eu-label">{label}</span><span class="num">{value}</span></div>
            }).collect_view()}
        </div>
        {f.tracking_number.clone().map(|number| view! {
            <div class="line">
                <span class="eu-label">{t("fulfillment.tracking_number")}</span>
                <Copyable value=number label=t("fulfillment.copy_tracking")/>
            </div>
        })}
        <div class="divider" hidden=move || !table.get()>
            <dl class="totals" aria-label=t("order.items")>{rows}</dl>
        </div>
    }
}

#[derive(Clone, PartialEq)]
pub enum FulfillmentPanel {
    Fulfill(String),
    Track(String),
}

/// Opens `next` unless it is already open, so reopening keeps what was typed.
pub fn open_panel(panel: RwSignal<Option<FulfillmentPanel>>, next: FulfillmentPanel) -> bool {
    if panel.with_untracked(|open| open.as_ref() == Some(&next)) {
        return false;
    }
    panel.set(Some(next));
    true
}

#[derive(Clone, Copy)]
struct Shipping {
    api: StoredValue<StoreClient>,
    order: StoredValue<String>,
    detail: Load<(Context, Order)>,
    list: Load<Vec<Fulfillment>>,
    writable: bool,
    busy: RwSignal<bool>,
    doing: RwSignal<Option<String>>,
    panel: RwSignal<Option<FulfillmentPanel>>,
    order_error: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    billing: Option<Billing>,
    downloads: Downloads,
}

impl Shipping {
    fn open(self, panel: FulfillmentPanel) {
        if self.busy.get_untracked() {
            return;
        }
        if open_panel(self.panel, panel) {
            self.error.set(None);
            self.notice.set(None);
        }
    }

    fn fulfilling(self) -> bool {
        self.panel
            .with(|p| matches!(p, Some(FulfillmentPanel::Fulfill(_))))
    }

    /// Sends one fulfillment write and then shows the order and its fulfillments as they now are.
    fn send(
        self,
        call: Call,
        done: String,
        banner: &'static str,
        form: Option<(RwSignal<Fields>, RwSignal<Option<String>>)>,
    ) {
        if self.busy.get_untracked() || !self.writable {
            return;
        }
        self.busy.set(true);
        self.doing.set(Some(call.path.clone()));
        self.order_error.set(None);
        if let Some(billing) = self.billing {
            billing.clear();
        }
        self.error.set(None);
        self.notice.set(None);
        self.downloads.clear();
        let (api, order) = (self.api.get_value(), self.order.get_value());
        spawn_write(async move {
            let result = call.send::<Fulfillment>(&api).await;
            let refresh = match &result {
                Ok(_) => true,
                Err(err) => stale(err),
            };
            let fresh = if refresh {
                let now = reread_order(&api, &order).await;
                let list =
                    api::list::<Fulfillment>(&api, &format!("/orders/{order}/fulfillments")).await;
                let links = self.downloads.fetch(&api, &order).await;
                Some((now, list, links))
            } else {
                None
            };
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            self.doing.set(None);
            match result {
                Ok(_) => self.notice.set(Some(done)),
                Err(err) => match form {
                    Some((errors, error)) if !refresh => {
                        errors.try_set(field_errors(&err));
                        error.try_set(Some(fulfillment_error(&err, banner, &TRACKING)));
                    }
                    _ => self.error.set(Some(fulfillment_error(&err, banner, &[]))),
                },
            }
            if let Some((fresh, list, links)) = fresh {
                self.downloads.show(links);
                self.panel.set(None);
                self.list.replace(list);
                show_order(self.detail, fresh);
            }
        });
    }

    fn act(self, id: &str, action: &str, done: &'static str, banner: &'static str) {
        let path = fulfillment_path(&self.order.get_value(), id, action);
        self.send(Call::new("POST", path, None), done.into(), banner, None);
    }

    fn opener(self, id: String, label: &'static str, accent: bool) -> impl IntoView {
        let id = StoredValue::new(id);
        move || {
            let variant = if accent && !self.fulfilling() {
                ButtonVariant::Default
            } else {
                ButtonVariant::Outline
            };
            view! {
                <Button
                    variant=variant
                    disabled=self.busy
                    on_click=Callback::new(move |_| self.open(FulfillmentPanel::Fulfill(id.get_value())))
                >
                    {label}
                </Button>
            }
        }
    }

    fn header_action(self) -> impl IntoView {
        move || {
            let only = self.list.state.with(|l| match l {
                Some(Ok(list)) => {
                    let mut open = list.iter().filter(|f| f.open());
                    match (open.next(), open.next()) {
                        (Some(f), None) => Some((f.id.clone(), f.action())),
                        _ => None,
                    }
                }
                _ => None,
            });
            only.map(|(id, label)| self.opener(id, label, true))
        }
    }

    fn close_button(self) -> impl IntoView {
        view! {
            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>
                {t("common.close_form")}
            </Button>
        }
    }

    fn card(self, placed: bool, lines: Vec<Line>, timezone: String) -> AnyView {
        let lines = StoredValue::new(lines);
        let timezone = StoredValue::new(timezone);
        view! {
            <Card title=t("fulfillment.title")>
                <Banner message=self.error/>
                <Banner message=self.notice tone="success"/>
                {self.list.view_as(None, t("fulfillment.loading"), t("fulfillment.error"), move |list: Vec<Fulfillment>| {
                    if list.is_empty() {
                        return view! { <EmptyState heading=t("fulfillment.empty") body=t("fulfillment.empty_body")/> }.into_any();
                    }
                    let open: Vec<String> = list.iter().filter(|f| f.open()).map(|f| f.id.clone()).collect();
                    let several = open.len() > 1;
                    let first = open.into_iter().next();
                    view! {
                        <ul class="variant-list">
                            {list.into_iter().map(|f| {
                                let own = several && f.open();
                                let accent = first.as_ref() == Some(&f.id);
                                self.block(f, placed && self.writable, own.then_some(accent), lines, timezone)
                            }).collect_view()}
                        </ul>
                    }
                    .into_any()
                })}
            </Card>
        }
        .into_any()
    }

    fn block(
        self,
        f: Fulfillment,
        writable: bool,
        own: Option<bool>,
        lines: StoredValue<Vec<Line>>,
        timezone: StoredValue<String>,
    ) -> impl IntoView {
        let own_id = f.id.clone();
        let table = Signal::derive(move || {
            !self
                .panel
                .with(|p| matches!(p, Some(FulfillmentPanel::Fulfill(id)) if *id == own_id))
        });
        let summary =
            lines.with_value(|l| timezone.with_value(|tz| fulfillment_summary(&f, l, tz, table)));
        let label = f.number.clone();
        let f = StoredValue::new(f);
        let confirm = RwSignal::new(false);
        let actions = writable.then(|| {
            move || {
                let f = f.get_value();
                match self.panel.get() {
                    Some(FulfillmentPanel::Fulfill(id)) if id == f.id && f.open() => {
                        return self.fulfill_form(f, lines).into_any();
                    }
                    Some(FulfillmentPanel::Track(id)) if id == f.id => {
                        return self.tracking_form(f).into_any();
                    }
                    _ => {}
                }
                let id = StoredValue::new(f.id.clone());
                let busy = self.busy;
                let doing = move |action: &'static str| {
                    let path = fulfillment_path(&self.order.get_value(), &id.get_value(), action);
                    Signal::derive(move || self.doing.with(|d| d.as_ref() == Some(&path)))
                };
                if f.open() {
                    let canceling = doing("/cancel");
                    return view! {
                        <div class="actions">
                            <Button variant=ButtonVariant::Destructive disabled=busy loading=canceling on_click=Callback::new(move |_| confirm.set(true))>
                                {t("fulfillment.cancel")}
                            </Button>
                            {own.map(|accent| self.opener(f.id.clone(), f.action(), accent))}
                        </div>
                        <ConfirmDialog
                            open=confirm
                            title=t("fulfillment.cancel")
                            message=t("fulfillment.cancel_confirm")
                            confirm_label=t("fulfillment.cancel")
                            dismiss_label=t("fulfillment.keep")
                            destructive=true
                            on_confirm=Callback::new(move |()| self.act(&id.get_value(), "/cancel", t("fulfillment.canceled"), t("fulfillment.cancel_error")))
                        />
                    }
                    .into_any();
                }
                if f.status != "fulfilled" || f.fulfillment_type == "digital" {
                    return ().into_any();
                }
                let delivering = doing("/mark_delivered");
                let deliver = if f.tracked() {
                    t("fulfillment.deliver")
                } else {
                    t("fulfillment.picked_up")
                };
                view! {
                    <div class="actions">
                        {f.tracked().then(|| view! {
                            <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| self.open(FulfillmentPanel::Track(id.get_value())))>
                                {t("fulfillment.edit_tracking")}
                            </Button>
                        })}
                        <Button
                            variant=ButtonVariant::Outline
                            disabled=busy
                            loading=delivering
                            on_click=Callback::new(move |_| self.act(&id.get_value(), "/mark_delivered", t("fulfillment.delivered"), t("fulfillment.deliver_error")))
                        >
                            {deliver}
                        </Button>
                    </div>
                }
                .into_any()
            }
        });
        view! {
            <li class="variant" aria-label=label>
                {summary}
                {actions}
            </li>
        }
    }

    fn fulfill_form(self, f: Fulfillment, lines: StoredValue<Vec<Line>>) -> impl IntoView {
        let id = StoredValue::new(f.id.clone());
        let label = f.action();
        let order = self.order.get_value();
        let fresh = load_with(self.api.get_value(), move |api| {
            let path = format!("/orders/{}/fulfillments", encode(&order));
            async move { api::list::<Fulfillment>(&api, &path).await }
        });
        let find = move |list: &[Fulfillment]| {
            id.with_value(|id| list.iter().find(|f| f.id == *id && f.open()).cloned())
        };
        Effect::new(move |_| {
            let gone = fresh
                .state
                .with(|s| matches!(s, Some(Ok(list)) if find(list).is_none()));
            if gone && !self.busy.get() {
                self.panel.set(None);
                let (api, order) = (self.api.get_value(), self.order.get_value());
                spawn_write(async move {
                    let path = format!("/orders/{}/fulfillments", encode(&order));
                    let lists = async {
                        let list = api::list::<Fulfillment>(&api, &path).await;
                        let links = self.downloads.fetch(&api, &order).await;
                        move || {
                            self.downloads.show(links);
                            self.error.set(Some(t("error.fulfillment_changed").into()));
                            self.list.replace(list);
                        }
                    };
                    resync(&api, &order, self.busy, self.detail, lists).await;
                });
            }
        });
        let busy = self.busy;
        let doing = Signal::derive(move || self.doing.with(Option::is_some));
        view! {
            <div class="stack divider">
                <h3>{label}</h3>
                {fresh.view_as(None, t("fulfillment.fulfill_loading"), t("fulfillment.error"), move |list: Vec<Fulfillment>| {
                    let Some(now) = find(&list) else {
                        return ().into_any();
                    };
                    let form = lines.with_value(|l| FulfillForm::new(&now, l));
                    if let Some(first) = form.lines.with_value(|l| l.first().map(|(u, _)| u.line_item_id.clone())) {
                        crate::inventory::focus_later(format!("fulfill-{first}"));
                    }
                    let rows = form.lines.get_value().into_iter().map(|(u, value)| {
                        let label = format!("{} {}", t("transfer.quantity_of"), u.name);
                        let left = format!("{} {}", t("fulfillment.unfulfilled"), u.quantity);
                        view! {
                            <div class="variant-field">
                                <TextField
                                    id=format!("fulfill-{}", u.line_item_id)
                                    label=label
                                    value=value
                                    kind="number"
                                    disabled=busy
                                    error=error_for(form.errors, u.line_item_id)
                                />
                                <span class="eu-label num">{left}</span>
                                {u.backordered.then(|| view! { <span class="eu-label">{t("error.backordered_units")}</span> })}
                            </div>
                        }
                    }).collect_view();
                    view! {
                        <form
                            class="stack"
                            aria-label=label
                            novalidate
                            on:submit=move |event| {
                                event.prevent_default();
                                if busy.get_untracked() {
                                    return;
                                }
                                if let Some(call) = form.call(&self.order.get_value(), &id.get_value()) {
                                    self.send(call, saved(t("fulfillment.title")), t("fulfillment.fulfill_error"), Some((form.errors, form.error)));
                                }
                            }
                        >
                            <Banner message=form.error/>
                            <p class="eu-label">{if form.tracked { t("fulfillment.fulfill_help") } else { t("fulfillment.fulfill_help_plain") }}</p>
                            {rows}
                            {form.tracked.then(|| form.tracking.fields(form.errors, busy, false))}
                            <Checkbox legend=t("fulfillment.customer") label=t("fulfillment.notify") value=form.notify disabled=busy/>
                            <div class="actions">
                                {self.close_button()}
                                <Button submit=true disabled=busy loading=doing>
                                    {move || if doing.get() { t("fulfillment.fulfilling") } else { label }}
                                </Button>
                            </div>
                        </form>
                    }
                    .into_any()
                })}
                <Show when=move || !fresh.state.with(|s| matches!(s, Some(Ok(_))))>
                    <div class="actions">{self.close_button()}</div>
                </Show>
            </div>
        }
    }

    fn tracking_form(self, f: Fulfillment) -> impl IntoView {
        let form = TrackingForm::new(&f);
        crate::inventory::focus_later("tracking-number".into());
        let id = StoredValue::new(f.id);
        let busy = self.busy;
        let doing = Signal::derive(move || self.doing.with(Option::is_some));
        let accent = self
            .list
            .state
            .with_untracked(|l| !matches!(l, Some(Ok(list)) if list.iter().any(Fulfillment::open)));
        let variant = if accent {
            ButtonVariant::Default
        } else {
            ButtonVariant::Outline
        };
        view! {
            <form
                class="stack divider"
                aria-label=t("fulfillment.edit_tracking")
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    if busy.get_untracked() {
                        return;
                    }
                    if let Some(call) = form.call(&self.order.get_value(), &id.get_value()) {
                        self.send(call, saved(t("fulfillment.tracking")), t("fulfillment.tracking_error"), Some((form.errors, form.error)));
                    }
                }
            >
                <h3>{t("fulfillment.edit_tracking")}</h3>
                <Banner message=form.error/>
                <Show when=move || form.tracking.number.with(String::is_empty)>
                    <p class="eu-label">{t("fulfillment.tracking_help")}</p>
                </Show>
                {form.tracking.fields(form.errors, busy, true)}
                <div class="actions">
                    {self.close_button()}
                    <Button variant=variant submit=true disabled=busy loading=doing>
                        {move || if doing.get() { t("fulfillment.saving_tracking") } else { t("fulfillment.save_tracking") }}
                    </Button>
                </div>
            </form>
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentAction {
    Capture,
    Void,
    Refund,
}

impl PaymentAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Capture => t("payment.capture"),
            Self::Void => t("payment.void"),
            Self::Refund => t("refund.issue"),
        }
    }

    fn pending(self) -> &'static str {
        match self {
            Self::Capture => t("payment.capturing"),
            Self::Void => t("payment.voiding"),
            Self::Refund => t("refund.issuing"),
        }
    }

    fn failure(self) -> &'static str {
        match self {
            Self::Capture => t("payment.capture_error"),
            Self::Void => t("payment.void_error"),
            Self::Refund => t("refund.issue_error"),
        }
    }

    pub fn confirmation(self, payment: &Payment, amount: &str) -> String {
        let copy = match self {
            Self::Capture => t("payment.capture_confirm"),
            Self::Refund => t("refund.confirm"),
            Self::Void => return t("payment.void_confirm").into(),
        };
        copy.replace("{amount}", &payment.money(amount))
            .replace("{payment method}", &payment.method())
    }

    fn dismiss(self) -> &'static str {
        match self {
            Self::Capture => t("payment.leave_uncaptured"),
            Self::Void | Self::Refund => t("payment.keep"),
        }
    }

    pub fn call(self, order: &str, payment: &str, amount: &str) -> Call {
        let path = |action| {
            format!(
                "/orders/{}/payments/{}/{action}",
                encode(order),
                encode(payment)
            )
        };
        match self {
            Self::Capture => Call::new("POST", path("capture"), Some(json!({ "amount": amount }))),
            Self::Void => Call::new("POST", path("void"), None),
            Self::Refund => Call::new(
                "POST",
                format!("/orders/{}/refunds", encode(order)),
                Some(json!({ "payment_id": payment, "amount": amount })),
            ),
        }
    }

    /// The action, payment, and amount a [`PaymentAction::call`] sends.
    pub fn of(call: &Call) -> Option<(Self, String, String)> {
        let field = |name: &str| {
            call.body
                .as_ref()
                .and_then(|b| b[name].as_str())
                .map(str::to_owned)
        };
        let parts: Vec<&str> = call.path.split('/').collect();
        match parts.as_slice() {
            ["", "orders", _, "refunds"] => {
                Some((Self::Refund, field("payment_id")?, field("amount")?))
            }
            ["", "orders", _, "payments", id, "capture"] => {
                Some((Self::Capture, (*id).to_owned(), field("amount")?))
            }
            ["", "orders", _, "payments", id, "void"] => {
                Some((Self::Void, (*id).to_owned(), String::new()))
            }
            _ => None,
        }
    }

    pub fn allowed(self, permissions: &Permissions) -> bool {
        permissions.can(match self {
            Self::Refund => "write_refunds",
            Self::Capture | Self::Void => "write_payments",
        })
    }

    fn retry_label(self) -> &'static str {
        match self {
            Self::Capture => t("payment.retry_capture"),
            Self::Void => t("payment.retry_void"),
            Self::Refund => t("refund.retry"),
        }
    }

    /// The message after the kernel answered, and whether it reports a failure.
    pub fn outcome(self, status: &str, unknown: bool) -> (&'static str, bool) {
        match (self, status) {
            _ if unknown => (t("payment.unknown"), true),
            (Self::Capture, "completed") => (t("payment.captured"), false),
            (Self::Void, "void") => (t("payment.voided"), false),
            (Self::Refund, "completed") => (t("refund.issued"), false),
            (Self::Refund, "requested") => (t("refund.requested"), false),
            (Self::Capture | Self::Void, "processing") => (t("payment.requested"), false),
            _ => (self.failure(), true),
        }
    }
}

/// Splits a decimal string into its whole and fraction digits without padding zeros.
fn digits(value: &str) -> (&str, &str) {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    (
        whole.trim_start_matches('0'),
        fraction.trim_end_matches('0'),
    )
}

fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    let ((aw, af), (bw, bf)) = (digits(a), digits(b));
    aw.len()
        .cmp(&bw.len())
        .then_with(|| aw.cmp(bw))
        .then_with(|| af.cmp(bf))
}

/// A positive amount written with the decimals of `like`, a kernel amount in the same currency.
pub fn amount_like(value: &str, like: &str) -> Option<String> {
    let value = value.trim();
    if !is_price(value) || is_zero(value) {
        return None;
    }
    let scale = like.split_once('.').map_or(0, |(_, f)| f.len());
    let (whole, fraction) = digits(value);
    if fraction.len() > scale {
        return None;
    }
    let whole = if whole.is_empty() { "0" } else { whole };
    Some(match scale {
        0 => whole.to_owned(),
        _ => format!("{whole}.{fraction:0<scale$}"),
    })
}

pub fn payment_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("provider_outcome_unknown", t("payment.unknown")),
        ("payment_in_progress", t("error.payment_in_progress")),
        ("capture_in_flight", t("error.payment_in_progress")),
        ("refund_amount_exceeds_balance", t("refund.exceeds")),
        ("payment_not_refundable", t("error.payment_changed")),
        ("currency_mismatch", t("error.currency_mismatch")),
        (
            "idempotency_key_in_progress",
            t("error.payment_in_progress"),
        ),
        ("idempotency_outcome_unknown", t("payment.unknown")),
        ("payment_failed", t("error.payment_failed")),
        ("provider_unavailable", t("error.provider_unavailable")),
        ("capture_exceeds_payment_amount", t("payment.capture_full")),
        ("partial_capture_unsupported", t("payment.capture_full")),
        ("capture_exceeds_amount_owed", t("error.capture_owed")),
        ("payment_not_capturable", t("error.payment_changed")),
        ("payment_not_voidable", t("error.payment_changed")),
        ("concurrent_update", t("error.payment_changed")),
        ("not_found", t("error.payment_changed")),
    ];
    known_error(err, &known, banner, shown)
}

/// The amount field of the capture and refund forms.
#[derive(Clone, Copy)]
pub struct AmountForm {
    pub amount: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
}

impl AmountForm {
    pub fn new() -> Self {
        Self {
            amount: RwSignal::new(String::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn reset(self, action: PaymentAction, payment: &Payment) {
        self.amount.set(match action {
            PaymentAction::Capture => payment.amount.clone(),
            PaymentAction::Void | PaymentAction::Refund => String::new(),
        });
        self.errors.set(Fields::new());
        self.error.set(None);
    }

    /// The checked amount, or `None` after marking the field.
    pub fn check(self, action: PaymentAction, payment: &Payment) -> Option<String> {
        self.check_with(action, payment, |_| false)
    }

    /// Like [`AmountForm::check`], letting a retry of an unsettled refund past the balance,
    /// which that refund may already have lowered.
    pub fn check_with(
        self,
        action: PaymentAction,
        payment: &Payment,
        retry: impl Fn(&str) -> bool,
    ) -> Option<String> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let checked = match amount_like(&self.amount.get_untracked(), &payment.amount) {
            None => Err(t("payment.amount_invalid")),
            Some(amount) => match action {
                PaymentAction::Capture if compare(&amount, &payment.amount).is_ne() => {
                    Err(t("payment.capture_full"))
                }
                PaymentAction::Refund
                    if compare(&amount, &payment.refundable_amount).is_gt() && !retry(&amount) =>
                {
                    Err(t("refund.exceeds"))
                }
                _ => Ok(amount),
            },
        };
        checked
            .map_err(|message| {
                self.errors
                    .set(Fields::from([("amount".into(), message.into())]));
            })
            .ok()
    }

    /// Shows a failed write on this form when `open` and the amount was refused,
    /// otherwise on `card`. Returns whether the form stays open.
    pub fn refuse(
        self,
        action: PaymentAction,
        err: &ClientError,
        open: bool,
        card: RwSignal<Option<String>>,
    ) -> bool {
        let mut fields = field_errors(err);
        if err.code() == "refund_amount_exceeds_balance" {
            fields.insert("amount".into(), t("refund.exceeds").into());
        }
        if open && action != PaymentAction::Void && fields.contains_key("amount") {
            self.errors.set(fields);
            self.error
                .set(Some(known_error(err, &[], action.failure(), &["amount"])));
            return true;
        }
        card.set(Some(payment_error(err, action.failure(), &[])));
        false
    }
}

impl Default for AmountForm {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize)]
struct Settled {
    status: String,
    #[serde(default)]
    outcome_unknown: bool,
}

type PaymentPanel = (PaymentAction, String);

#[derive(Clone, Copy)]
struct Billing {
    api: StoredValue<StoreClient>,
    order: StoredValue<String>,
    detail: Load<(Context, Order)>,
    list: Load<Vec<Payment>>,
    refunds: Option<Load<Vec<Refund>>>,
    balance: Load<Vec<Payment>>,
    permissions: StoredValue<std::sync::Arc<Permissions>>,
    busy: RwSignal<bool>,
    doing: RwSignal<Option<PaymentPanel>>,
    panel: RwSignal<Option<PaymentPanel>>,
    form: AmountForm,
    retries: Retries,
    order_error: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    /// The fulfillment card's messages and open form.
    others: Option<(
        RwSignal<Option<String>>,
        RwSignal<Option<String>>,
        RwSignal<Option<FulfillmentPanel>>,
    )>,
    downloads: Downloads,
}

impl Billing {
    fn clear(self) {
        self.error.set(None);
        self.notice.set(None);
    }

    fn actions(self, payment: &Payment) -> Vec<PaymentAction> {
        self.permissions.with_value(|p| payment.actions(p))
    }

    fn open(self, action: PaymentAction, payment: &Payment) {
        if self.busy.get_untracked() {
            return;
        }
        self.clear();
        self.form.reset(action, payment);
        self.panel.set(Some((action, payment.id.clone())));
        if action == PaymentAction::Refund {
            self.balance.state.set(None);
            self.balance.reload();
        }
        focus_later("payment-amount".into());
    }

    /// Sends one payment write and then shows the order and its payments as they now are.
    fn send(self, action: PaymentAction, payment: String, amount: &str) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.doing.set(Some((action, payment.clone())));
        self.order_error.set(None);
        self.clear();
        self.downloads.clear();
        if let Some((error, notice, panel)) = self.others {
            error.set(None);
            notice.set(None);
            // Refreshing the order would reset what was typed in a fulfillment form.
            panel.set(None);
        }
        let (api, order) = (self.api.get_value(), self.order.get_value());
        let call = action.call(&order, &payment, amount);
        spawn_write(async move {
            let result = self.retries.send::<Settled>(&api, call).await;
            let captured = action == PaymentAction::Capture
                && result
                    .as_ref()
                    .is_ok_and(|done| done.status == "completed" && !done.outcome_unknown);
            let shipped = if captured {
                self.downloads.await_delivery(&api, &order).await
            } else {
                None
            };
            let links = self.downloads.fetch(&api, &order).await;
            let fresh = reread_order(&api, &order).await;
            let now = api::list::<Payment>(&api, &format!("/orders/{order}/payments")).await;
            let refunded = match self.refunds {
                Some(_) => {
                    Some(api::list::<Refund>(&api, &format!("/orders/{order}/refunds")).await)
                }
                None => None,
            };
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            self.doing.set(None);
            let still = now.as_ref().is_ok_and(|list| {
                list.iter()
                    .any(|p| p.id == payment && self.actions(p).contains(&action))
            });
            let mut keep = false;
            match result {
                Ok(done) => match action.outcome(&done.status, done.outcome_unknown) {
                    (message, true) => self.error.set(Some(message.into())),
                    (message, false) => self.notice.set(Some(message.into())),
                },
                Err(err) => {
                    let open = still
                        && self.panel.with_untracked(|p| {
                            p.as_ref()
                                .is_some_and(|(a, id)| *a == action && *id == payment)
                        });
                    keep = self.form.refuse(action, &err, open, self.error);
                }
            }
            if keep {
                self.balance.replace(now.clone());
            } else {
                self.panel.set(None);
            }
            self.list.replace(now);
            self.downloads.show(links);
            if let (Some((list, _)), Some(shipped)) = (self.downloads.shipped, shipped) {
                list.replace(shipped);
            }
            if let (Some(refunds), Some(refunded)) = (self.refunds, refunded) {
                refunds.replace(refunded);
            }
            show_order(self.detail, fresh);
        });
    }

    fn card(self, status: String, unsettled: Option<&'static str>) -> impl IntoView {
        view! {
            <Card title=t("payment.title")>
                <Banner message=self.error/>
                <Banner message=self.notice tone="success"/>
                {self.list.view(None, move |list: Vec<Payment>| {
                    payments_with(list, &status, unsettled, |payment| self.controls(payment.clone()))
                })}
            </Card>
        }
    }

    /// Offers to resend each held write of `payment`, whatever the payment allows now.
    fn held(self, payment: &Payment) -> Vec<AnyView> {
        self.retries
            .held()
            .iter()
            .filter_map(PaymentAction::of)
            .filter(|(action, id, _)| {
                *id == payment.id && self.permissions.with_value(|p| action.allowed(p))
            })
            .map(|(action, id, amount)| {
                let what = match action {
                    PaymentAction::Void => action.label().to_owned(),
                    _ => format!("{} ({})", action.label(), payment.money(&amount)),
                };
                let note = t("payment.held").replace("{action}", &what);
                let confirm = RwSignal::new(false);
                let dialog = self.dialog(action, payment, amount, confirm);
                let doing = Signal::derive(move || {
                    self.doing
                        .with(|d| d.as_ref().is_some_and(|(a, i)| *a == action && *i == id))
                });
                view! {
                    <div class="stack tight divider">
                        <p class="eu-label">{note}</p>
                        <div class="actions start">
                            <Button
                                variant=ButtonVariant::Outline
                                disabled=self.busy
                                loading=doing
                                on_click=Callback::new(move |_| confirm.set(true))
                            >
                                {move || if doing.get() { action.pending() } else { action.retry_label() }}
                            </Button>
                        </div>
                        {dialog}
                    </div>
                }
                .into_any()
            })
            .collect()
    }

    fn controls(self, payment: Payment) -> AnyView {
        let held = self.held(&payment);
        let actions = self.actions(&payment);
        if actions.is_empty() {
            return held.into_any();
        }
        view! { {held} {self.offered(payment, actions)} }.into_any()
    }

    fn offered(self, payment: Payment, actions: Vec<PaymentAction>) -> AnyView {
        let payment = StoredValue::new(payment);
        let voiding = RwSignal::new(false);
        (move || {
            let p = payment.get_value();
            if let Some((action, id)) = self.panel.get()
                && id == p.id
                && actions.contains(&action)
            {
                if action == PaymentAction::Refund {
                    return self.refund_form(id).into_any();
                }
                return view! {
                    <div class="stack divider">
                        <h3>{action.label()}</h3>
                        {self.form(action, p)}
                    </div>
                }
                .into_any();
            }
            let busy = self.busy;
            let buttons = actions
                .iter()
                .map(|&action| {
                    let id = p.id.clone();
                    let doing = Signal::derive(move || {
                        self.doing
                            .with(|d| d.as_ref().is_some_and(|(a, i)| *a == action && *i == id))
                    });
                    let variant = if action == PaymentAction::Void {
                        ButtonVariant::Destructive
                    } else {
                        ButtonVariant::Outline
                    };
                    view! {
                        <Button
                            variant=variant
                            disabled=busy
                            loading=doing
                            on_click=Callback::new(move |_| {
                                if action == PaymentAction::Void {
                                    voiding.set(true);
                                } else {
                                    payment.with_value(|p| self.open(action, p));
                                }
                            })
                        >
                            {move || if doing.get() { action.pending() } else { action.label() }}
                        </Button>
                    }
                })
                .collect_view();
            let dialog = actions
                .contains(&PaymentAction::Void)
                .then(|| self.dialog(PaymentAction::Void, &p, String::new(), voiding));
            view! {
                <div class="actions start">{buttons}</div>
                {dialog}
            }
            .into_any()
        })
        .into_any()
    }

    fn dialog(
        self,
        action: PaymentAction,
        payment: &Payment,
        amount: String,
        open: RwSignal<bool>,
    ) -> impl IntoView + use<> {
        let message = action.confirmation(payment, &amount);
        let id = payment.id.clone();
        view! {
            <ConfirmDialog
                open=open
                title=action.label()
                message=message
                confirm_label=action.label()
                dismiss_label=action.dismiss()
                destructive=action != PaymentAction::Capture
                on_confirm=Callback::new(move |()| self.send(action, id.clone(), &amount))
            />
        }
    }

    fn close_button(self) -> impl IntoView {
        view! {
            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>
                {t("common.close_form")}
            </Button>
        }
    }

    /// Reads the payment's current balance before offering the refund form.
    fn refund_form(self, id: String) -> impl IntoView {
        let id = StoredValue::new(id);
        let find = move |list: &[Payment]| {
            id.with_value(|id| {
                list.iter()
                    .find(|p| p.id == *id && self.actions(p).contains(&PaymentAction::Refund))
                    .cloned()
            })
        };
        Effect::new(move |_| {
            let gone = self.balance.state.with(|s| match s {
                Some(Ok(list)) if find(list).is_none() => Some(list.clone()),
                _ => None,
            });
            if gone.is_some() {
                if self.busy.get() {
                    return;
                }
                self.panel.set(None);
                if let Some((_, _, panel)) = self.others {
                    panel.set(None);
                }
                let (api, order) = (self.api.get_value(), self.order.get_value());
                spawn_write(async move {
                    let path = |list: &str| format!("/orders/{}/{list}", encode(&order));
                    let lists = async {
                        let now = api::list::<Payment>(&api, &path("payments")).await;
                        let refunded = match self.refunds {
                            Some(_) => Some(api::list::<Refund>(&api, &path("refunds")).await),
                            None => None,
                        };
                        let links = self.downloads.fetch(&api, &order).await;
                        move || {
                            self.downloads.show(links);
                            self.error.set(Some(t("error.payment_changed").into()));
                            self.list.replace(now);
                            if let (Some(refunds), Some(refunded)) = (self.refunds, refunded) {
                                refunds.replace(refunded);
                            }
                        }
                    };
                    resync(&api, &order, self.busy, self.detail, lists).await;
                });
            } else if self
                .balance
                .state
                .with_untracked(|s| matches!(s, Some(Ok(_))))
                && self.form.errors.with_untracked(Fields::is_empty)
            {
                focus_later("payment-amount".into());
            }
        });
        view! {
            <div class="stack divider">
                <h3>{t("refund.issue")}</h3>
                {self.balance.view_as(None, t("refund.balance_loading"), t("refund.balance_error"), move |list: Vec<Payment>| {
                    find(&list).map(|p| self.form(PaymentAction::Refund, p))
                })}
                <Show when=move || !self.balance.state.with(|s| matches!(s, Some(Ok(_))))>
                    <div class="actions">{self.close_button()}</div>
                </Show>
            </div>
        }
    }

    fn form(self, action: PaymentAction, payment: Payment) -> impl IntoView + use<> {
        let form = self.form;
        let busy = self.busy;
        let confirm = RwSignal::new(false);
        let checked = RwSignal::new(String::new());
        let label = format!("{} ({})", t("order.amount"), payment.currency);
        let help = match action {
            PaymentAction::Refund => {
                t("refund.help").replace("{refundable}", &payment.money(&payment.refundable_amount))
            }
            _ => t("payment.capture_help").into(),
        };
        let doing = Signal::derive(move || self.doing.with(Option::is_some));
        let payment = StoredValue::new(payment);
        view! {
            <>
                <form
                    class="stack"
                    aria-label=action.label()
                    novalidate
                    on:submit=move |event| {
                        event.prevent_default();
                        if busy.get_untracked() {
                            return;
                        }
                        let order = self.order.get_value();
                        let amount = payment.with_value(|p| {
                            form.check_with(action, p, |amount| {
                                self.retries.holds(&action.call(&order, &p.id, amount))
                            })
                        });
                        if let Some(amount) = amount {
                            checked.set(amount);
                            confirm.set(true);
                        }
                    }
                >
                    <Banner message=form.error/>
                    <p class="eu-label">{help}</p>
                    <TextField
                        id="payment-amount"
                        label=label
                        value=form.amount
                        disabled=busy
                        error=error_for(form.errors, "amount")
                    />
                    <div class="actions">
                        {self.close_button()}
                        <Button variant=ButtonVariant::Outline submit=true disabled=busy loading=doing>
                            {move || if doing.get() { action.pending() } else { action.label() }}
                        </Button>
                    </div>
                </form>
                {move || payment.with_value(|p| self.dialog(action, p, checked.get(), confirm))}
            </>
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Refund {
    pub amount: String,
    pub currency: String,
    pub status: String,
    #[serde(default)]
    pub outcome_unknown: bool,
    pub created_at: String,
}

/// The order's refunds, or `None` without calling the API when the caller cannot read them.
pub async fn refunds(
    api: &StoreClient,
    permissions: &Permissions,
    id: &str,
) -> Result<Option<Vec<Refund>>, ClientError> {
    if !permissions.can("read_refunds") {
        return Ok(None);
    }
    api::list(api, &format!("/orders/{}/refunds", encode(id)))
        .await
        .map(Some)
}

pub fn refund_rows(rows: Vec<Refund>, timezone: &str) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|refund| {
            let status = if refund.outcome_unknown {
                "outcome_unknown".to_owned()
            } else {
                refund.status
            };
            view! {
                <tr>
                    <td><MoneyText amount=refund.amount currency=refund.currency/></td>
                    <td><Badge status=status/></td>
                    <td><span class="eu-label">{date(&refund.created_at, timezone)}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! { <Table columns=vec![t("order.amount"), t("col.status"), t("refund.date")]>{body}</Table> }
}

/// A download link issued for an order line. Its token is left out on purpose.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Download {
    pub id: String,
    pub filename: String,
    pub access_counter: i32,
    pub authorized_clicks: Option<i64>,
    pub expires_at: Option<String>,
    pub expired: bool,
    pub access_limit_exceeded: bool,
    pub authorizable: bool,
}

impl Download {
    pub fn used(&self) -> String {
        match self.authorized_clicks {
            Some(limit) => format!("{} / {limit}", self.access_counter),
            None => self.access_counter.to_string(),
        }
    }

    pub fn state(&self) -> &'static str {
        if self.authorizable {
            "active"
        } else if self.expired {
            "expired"
        } else if self.access_limit_exceeded {
            "limit reached"
        } else {
            "unavailable"
        }
    }
}

pub fn downloads_path(order: &str) -> String {
    format!("/digital_links?filter[order_id][eq]={}", encode(order))
}

pub async fn reset_download(api: &StoreClient, id: &str) -> Result<Download, String> {
    Call::new("POST", format!("/digital_links/{}/reset", encode(id)), None)
        .send(api)
        .await
        .map_err(|err| {
            known_error(
                &err,
                &[("not_found", t("downloads.gone"))],
                t("downloads.reset_error"),
                &[],
            )
        })
}

fn is_digital(f: &Fulfillment) -> bool {
    f.fulfillment_type == "digital"
}

/// Whether an order has digital items, judged from its fulfillments and download links.
pub fn has_downloads(
    shipped: Option<&Result<Vec<Fulfillment>, ClientError>>,
    links: Option<&Result<Vec<Download>, ClientError>>,
) -> bool {
    let issued = matches!(links, Some(Ok(links)) if !links.is_empty());
    match shipped {
        Some(Ok(list)) => issued || list.iter().any(is_digital),
        // Without fulfillments, only the links themselves say whether there are downloads.
        _ => issued || matches!(links, Some(Err(_))),
    }
}

/// The read-only values of a download link.
pub fn download_summary(link: &Download, timezone: &str) -> impl IntoView + use<> {
    let expires = link
        .expires_at
        .as_deref()
        .map_or_else(|| t("downloads.never").to_owned(), |at| date(at, timezone));
    view! {
        <div class="actions start">
            <strong class="breakable">{link.filename.clone()}</strong>
            <Badge status=link.state()/>
        </div>
        <div class="checks">
            <div class="line"><span class="eu-label">{t("downloads.used")}</span><span class="num">{link.used()}</span></div>
            <div class="line"><span class="eu-label">{t("downloads.expires")}</span><span class="num">{expires}</span></div>
        </div>
    }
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

#[derive(Clone, Copy)]
struct Downloads {
    api: StoredValue<StoreClient>,
    order: StoredValue<String>,
    detail: Load<(Context, Order)>,
    list: Load<Vec<Download>>,
    shipped: Option<(Load<Vec<Fulfillment>>, RwSignal<Option<FulfillmentPanel>>)>,
    paying: RwSignal<Option<PaymentPanel>>,
    writable: bool,
    busy: RwSignal<bool>,
    doing: RwSignal<Option<String>>,
    order_error: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
}

impl Downloads {
    fn clear(self) {
        self.error.try_set(None);
        self.notice.try_set(None);
    }

    /// Reads the links again for a write on this page.
    async fn fetch(self, api: &StoreClient, order: &str) -> Result<Vec<Download>, ClientError> {
        api::list(api, &downloads_path(order)).await
    }

    fn show(self, links: Result<Vec<Download>, ClientError>) {
        self.list.replace(links);
    }

    /// Waits briefly for the kernel to deliver digital items after a capture.
    async fn await_delivery(
        self,
        api: &StoreClient,
        order: &str,
    ) -> Option<Result<Vec<Fulfillment>, ClientError>> {
        let (list, _) = self.shipped?;
        let waiting = |list: &[Fulfillment]| list.iter().any(|f| is_digital(f) && f.open());
        let pending = list
            .state
            .try_with_untracked(|s| matches!(s, Some(Ok(list)) if waiting(list)))
            .unwrap_or(false);
        if !pending {
            return None;
        }
        let path = format!("/orders/{}/fulfillments", encode(order));
        let mut now = api::list::<Fulfillment>(api, &path).await;
        for _ in 0..8 {
            if !now.as_ref().is_ok_and(|list| waiting(list)) || self.busy.is_disposed() {
                break;
            }
            pause(500).await;
            now = api::list::<Fulfillment>(api, &path).await;
        }
        Some(now)
    }

    fn reset(self, id: String) {
        if self.busy.get_untracked() || !self.writable {
            return;
        }
        self.busy.set(true);
        self.doing.set(Some(id.clone()));
        self.order_error.set(None);
        self.clear();
        let (api, order) = (self.api.get_value(), self.order.get_value());
        spawn_write(async move {
            let result = reset_download(&api, &id).await;
            let links = self.fetch(&api, &order).await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            self.doing.set(None);
            match result {
                Ok(_) => self.notice.set(Some(t("downloads.reset_done").into())),
                Err(message) => self.error.set(Some(message)),
            }
            self.show(links);
        });
    }

    fn refresh(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.clear();
        let (api, order) = (self.api.get_value(), self.order.get_value());
        // Refreshing the order would reset what was typed in another form.
        self.paying.set(None);
        if let Some((_, panel)) = self.shipped {
            panel.set(None);
        }
        self.busy.set(true);
        spawn_write(async move {
            let lists = async {
                let shipped = match self.shipped {
                    Some((list, _)) => {
                        let path = format!("/orders/{}/fulfillments", encode(&order));
                        Some((list, api::list::<Fulfillment>(&api, &path).await))
                    }
                    None => None,
                };
                let links = self.fetch(&api, &order).await;
                move || {
                    if let Some((list, shipped)) = shipped {
                        list.replace(shipped);
                    }
                    self.show(links);
                }
            };
            resync(&api, &order, self.busy, self.detail, lists).await;
        });
    }

    fn card(self, timezone: String) -> impl IntoView + use<> {
        let timezone = StoredValue::new(timezone);
        let shown = Memo::new(move |_| {
            self.list.state.with(|links| match self.shipped {
                Some((list, _)) => list.state.with(|shipped| match shipped {
                    None => matches!(links, Some(Ok(links)) if !links.is_empty()),
                    Some(shipped) => has_downloads(Some(shipped), links.as_ref()),
                }),
                None => has_downloads(None, links.as_ref()),
            })
        });
        let busy = self.busy;
        move || {
            shown.get().then(|| view! {
                <Card title=t("downloads.title")>
                    <Banner message=self.error/>
                    <Banner message=self.notice tone="success"/>
                    {self.list.view_as(None, t("downloads.loading"), t("downloads.error"), move |links: Vec<Download>| {
                        if links.is_empty() {
                            return view! {
                                <EmptyState heading=t("downloads.empty") body=t("downloads.empty_body")>
                                    <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| self.refresh())>
                                        {t("downloads.refresh")}
                                    </Button>
                                </EmptyState>
                            }
                            .into_any();
                        }
                        view! {
                            <ul class="variant-list">
                                {links.into_iter().map(|link| {
                                    let summary = timezone.with_value(|tz| download_summary(&link, tz));
                                    let id = StoredValue::new(link.id);
                                    let doing = Signal::derive(move || self.doing.with(|d| id.with_value(|id| d.as_ref() == Some(id))));
                                    view! {
                                        <li class="variant" aria-label=link.filename>
                                            {summary}
                                            {self.writable.then(|| view! {
                                                <div class="actions">
                                                    <Button
                                                        variant=ButtonVariant::Outline
                                                        disabled=busy
                                                        loading=doing
                                                        on_click=Callback::new(move |_| self.reset(id.get_value()))
                                                    >
                                                        {move || if doing.get() { t("downloads.resetting") } else { t("downloads.reset") }}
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
                </Card>
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReturnLine {
    pub id: String,
    pub fulfillment_item_id: String,
    pub line_item_id: String,
    pub quantity: i32,
    #[serde(default)]
    pub received_quantity: i32,
    #[serde(default)]
    pub resellable_quantity: i32,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OrderReturn {
    pub id: String,
    pub number: String,
    pub status: String,
    pub currency: String,
    #[serde(default)]
    pub memo: Option<String>,
    #[serde(default)]
    pub stock_location_id: String,
    #[serde(default)]
    pub refund_method: Option<String>,
    #[serde(default)]
    pub settlement_status: Option<String>,
    pub refund_total: String,
    pub refundable_total: String,
    #[serde(default)]
    pub restocked: i32,
    #[serde(default)]
    pub lines: Vec<ReturnLine>,
}

impl OrderReturn {
    pub fn pending(&self) -> bool {
        self.settlement_status.as_deref() == Some("pending")
    }

    pub fn failed(&self) -> bool {
        self.settlement_status.as_deref() == Some("failed")
    }

    pub fn open_receive(&self) -> bool {
        matches!(self.status.as_str(), "approved" | "received")
            && self
                .lines
                .iter()
                .any(|line| line.received_quantity < line.quantity)
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReturnReason {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Returnable {
    pub fulfillment_item_id: String,
    pub name: String,
    pub left: i32,
}

pub fn returns_path(order: &str) -> String {
    format!("/orders/{}/returns", encode(order))
}

pub fn return_path(order: &str, id: &str, action: &str) -> String {
    format!("{}/{}/{}", returns_path(order), encode(id), action)
}

/// Shipped units minus quantities already on returns that are not canceled.
pub fn returnable(
    shipped: &[Fulfillment],
    returns: &[OrderReturn],
    lines: &[Line],
) -> Vec<Returnable> {
    let mut taken = std::collections::BTreeMap::<&str, i32>::new();
    for record in returns.iter().filter(|record| record.status != "canceled") {
        for line in &record.lines {
            *taken.entry(line.fulfillment_item_id.as_str()).or_default() += line.quantity;
        }
    }
    let mut out = Vec::new();
    for fulfillment in shipped {
        for item in &fulfillment.items {
            if item.status != "shipped" && item.status != "returned" {
                continue;
            }
            let left = item
                .quantity
                .saturating_sub(*taken.get(item.id.as_str()).unwrap_or(&0));
            if left <= 0 || item.id.is_empty() {
                continue;
            }
            let options = lines
                .iter()
                .find(|line| line.id == item.line_item_id)
                .map_or("", |line| line.options_text.as_str());
            out.push(Returnable {
                fulfillment_item_id: item.id.clone(),
                name: variant_label(&item.name, options),
                left,
            });
        }
    }
    out
}

fn return_stale(err: &ClientError) -> bool {
    matches!(
        err.code(),
        "not_found" | "not_approved" | "not_received" | "not_approvable" | "not_cancelable"
    )
}

pub fn return_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        (
            "quantity_exceeds_returnable",
            t("error.quantity_exceeds_returnable"),
        ),
        ("outside_return_window", t("error.outside_return_window")),
        ("refund_exceeds_balance", t("returns.refund_exceeds")),
        ("customer_required", t("returns.customer_required")),
        ("not_found", t("returns.changed")),
        ("not_approved", t("returns.changed")),
        ("not_received", t("returns.changed")),
        ("not_approvable", t("returns.changed")),
        ("not_cancelable", t("returns.changed")),
    ];
    known_error(err, &known, banner, shown)
}

async fn order_has_customer(
    api: &StoreClient,
    permissions: &Permissions,
    order: &Order,
) -> Result<bool, ClientError> {
    if order
        .customer_id
        .as_deref()
        .is_some_and(|id| !id.is_empty())
    {
        return Ok(true);
    }
    if !permissions.can("read_customers") {
        return Ok(false);
    }
    let Some(email) = order.email.as_deref().filter(|email| !email.is_empty()) else {
        return Ok(false);
    };
    let mut cursor: Option<String> = None;
    let customer = loop {
        let path = api::page_path("/customers", &[(SEARCH, email)], cursor.as_deref());
        let page = api.get::<Page<Customer>>(&path).await?;
        if let Some(found) = page
            .data
            .into_iter()
            .find(|customer| customer.email.eq_ignore_ascii_case(email))
        {
            break found;
        }
        match page.meta.next_cursor {
            Some(next) if !next.is_empty() => cursor = Some(next),
            _ => return Ok(false),
        }
    };
    #[derive(Deserialize)]
    struct Listed {
        id: String,
    }
    let mut cursor: Option<String> = None;
    loop {
        let path = match cursor.as_deref() {
            Some(cursor) if !cursor.is_empty() => {
                format!(
                    "{}&limit=25&cursor={}",
                    orders_path(&customer.id),
                    encode(cursor)
                )
            }
            _ => format!("{}&limit=25", orders_path(&customer.id)),
        };
        let page = api.get::<Page<Listed>>(&path).await?;
        if page.data.iter().any(|row| row.id == order.id) {
            return Ok(true);
        }
        match page.meta.next_cursor {
            Some(next) if !next.is_empty() => cursor = Some(next),
            _ => return Ok(false),
        }
    }
}

#[derive(Clone, PartialEq)]
enum ReturnPanel {
    Create,
    Receive(String),
    Refund(String),
}

#[derive(Clone, Copy)]
struct Returns {
    api: StoredValue<StoreClient>,
    order: StoredValue<String>,
    detail: Load<(Context, Order)>,
    list: Load<Vec<OrderReturn>>,
    shipped: Option<Load<Vec<Fulfillment>>>,
    permissions: StoredValue<std::sync::Arc<Permissions>>,
    writable: bool,
    reads_items: bool,
    busy: RwSignal<bool>,
    panel: RwSignal<Option<ReturnPanel>>,
    retries: Retries,
    error: RwSignal<Option<String>>,
    notice: RwSignal<Option<String>>,
    poll_done: RwSignal<bool>,
    polling: StoredValue<bool>,
    refunds: Option<Load<Vec<Refund>>>,
    payments: Option<Load<Vec<Payment>>>,
}

impl Returns {
    fn open(self, panel: ReturnPanel) {
        if self.busy.get_untracked() {
            return;
        }
        self.error.set(None);
        self.notice.set(None);
        self.panel.set(Some(panel));
    }

    fn send(
        self,
        call: Call,
        done: String,
        banner: &'static str,
        form: Option<(RwSignal<Fields>, RwSignal<Option<String>>)>,
    ) {
        if self.busy.get_untracked() || !self.writable {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        self.notice.set(None);
        let (api, order) = (self.api.get_value(), self.order.get_value());
        spawn_write(async move {
            let result = self.retries.send::<OrderReturn>(&api, call).await;
            let refresh = match &result {
                Ok(_) => true,
                Err(err) => return_stale(err),
            };
            let reloads = if refresh {
                let fresh = reread_order(&api, &order).await;
                let now = api::list::<OrderReturn>(&api, &returns_path(&order)).await;
                let shipped = match self.shipped {
                    Some(_) => Some(
                        api::list::<Fulfillment>(
                            &api,
                            &format!("/orders/{}/fulfillments", encode(&order)),
                        )
                        .await,
                    ),
                    None => None,
                };
                let refunded = match self.refunds {
                    Some(_) => Some(
                        api::list::<Refund>(&api, &format!("/orders/{}/refunds", encode(&order)))
                            .await,
                    ),
                    None => None,
                };
                let paid = match self.payments {
                    Some(_) => Some(
                        api::list::<Payment>(&api, &format!("/orders/{}/payments", encode(&order)))
                            .await,
                    ),
                    None => None,
                };
                Some((fresh, now, shipped, refunded, paid))
            } else {
                None
            };
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            match result {
                Ok(record) => {
                    let message = if done == t("returns.received") {
                        format!(
                            "{} {}",
                            done,
                            t("returns.restocked")
                                .replace("{count}", &record.restocked.to_string())
                        )
                    } else {
                        done
                    };
                    self.notice.set(Some(message));
                    self.panel.set(None);
                    self.poll_done.set(false);
                }
                Err(err) => match form {
                    Some((errors, error)) if !refresh => {
                        errors.try_set(field_errors(&err));
                        error.try_set(Some(return_error(&err, banner, &["quantity", "amount"])));
                    }
                    _ => self.error.set(Some(return_error(&err, banner, &[]))),
                },
            }
            let Some((fresh, now, shipped, refunded, paid)) = reloads else {
                return;
            };
            self.list.replace(now);
            if let (Some(list), Some(shipped)) = (self.shipped, shipped) {
                list.replace(shipped);
            }
            if let (Some(refunds), Some(refunded)) = (self.refunds, refunded) {
                refunds.replace(refunded);
            }
            if let (Some(payments), Some(paid)) = (self.payments, paid) {
                payments.replace(paid);
            }
            show_order(self.detail, fresh);
        });
    }

    fn refresh(self) {
        if self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(None);
        let (api, order) = (self.api.get_value(), self.order.get_value());
        spawn_write(async move {
            let now = api::list::<OrderReturn>(&api, &returns_path(&order)).await;
            let fresh = reread_order(&api, &order).await;
            if self.busy.is_disposed() {
                return;
            }
            self.busy.set(false);
            self.poll_done.set(false);
            self.list.replace(now);
            show_order(self.detail, fresh);
        });
    }

    fn card(self, order: Order, lines: Vec<Line>) -> AnyView {
        let lines = StoredValue::new(lines);
        let order = StoredValue::new(order);
        Effect::new(move |_| {
            let pending = self.list.state.with(
                |state| matches!(state, Some(Ok(list)) if list.iter().any(OrderReturn::pending)),
            );
            if pending && !self.poll_done.get() && !self.polling.get_value() {
                self.polling.set_value(true);
                spawn_write(async move {
                    for _ in 0..10 {
                        pause(3000).await;
                        if self.busy.is_disposed() {
                            return;
                        }
                        if self.busy.get_untracked() {
                            continue;
                        }
                        let api = self.api.get_value();
                        let path = returns_path(&self.order.get_value());
                        if let Ok(next) = api::list::<OrderReturn>(&api, &path).await {
                            let still = next.iter().any(OrderReturn::pending);
                            self.list.replace(Ok(next));
                            if !still {
                                break;
                            }
                        }
                    }
                    if !self.busy.is_disposed()
                        && self.list.state.with_untracked(|state| {
                            matches!(state, Some(Ok(list)) if list.iter().any(OrderReturn::pending))
                        })
                    {
                        self.poll_done.try_set(true);
                    }
                    self.polling.try_set_value(false);
                });
            }
        });
        let can_create = self.writable && self.reads_items;
        let create_lines = lines.clone();
        let offer_create = move || {
            if !can_create {
                return false;
            }
            let Some(shipped) = self.shipped else {
                return false;
            };
            let failed = shipped.state.with(|state| matches!(state, Some(Err(_))));
            if failed {
                return true;
            }
            let ready = shipped.state.with(|state| {
                state
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .cloned()
            });
            let returns = self.list.state.with(|state| {
                state
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .cloned()
            });
            match (ready, returns) {
                (Some(shipped), Some(returns)) => {
                    !returnable(&shipped, &returns, &create_lines.get_value()).is_empty()
                }
                _ => false,
            }
        };
        view! {
            <Card title=t("returns.title")>
                <Banner message=self.error/>
                <Banner message=self.notice tone="success"/>
                {move || {
                    let empty = self.list.state.with(|state| matches!(state, Some(Ok(rows)) if rows.is_empty()));
                    (offer_create() && !empty && self.panel.with(Option::is_none)).then(|| view! {
                        <div class="actions start">
                            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.open(ReturnPanel::Create))>
                                {t("returns.create")}
                            </Button>
                        </div>
                    })
                }}
                {move || {
                    let no_returns = self.list.state.with(|state| matches!(state, Some(Ok(rows)) if rows.is_empty()));
                    let loaded = self.shipped.is_some_and(|list| {
                        list.state.with(|state| matches!(state, Some(Ok(_))))
                    });
                    (can_create && no_returns && loaded && !offer_create()).then(|| view! {
                        <p class="eu-label">{t("returns.none_yet")}</p>
                    })
                }}
                {move || self.panel.get().map(|panel| match panel {
                    ReturnPanel::Create => self.create_form(lines).into_any(),
                    ReturnPanel::Receive(id) => self.receive_form(id, lines).into_any(),
                    ReturnPanel::Refund(id) => self.refund_form(id, order).into_any(),
                })}
                {self.list.view_as(None, t("returns.loading"), t("returns.error"), move |rows: Vec<OrderReturn>| {
                    if rows.is_empty() {
                        return view! {
                            <EmptyState heading=t("returns.empty") body=t("returns.empty_body")>
                                {move || (offer_create() && self.panel.with(Option::is_none)).then(|| view! {
                                    <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.open(ReturnPanel::Create))>
                                        {t("returns.create")}
                                    </Button>
                                })}
                            </EmptyState>
                        }.into_any();
                    }
                    view! {
                        <ul class="variant-list">
                            {rows.into_iter().map(|record| self.block(record, lines)).collect_view()}
                        </ul>
                    }.into_any()
                })}
            </Card>
        }
        .into_any()
    }

    fn block(self, record: OrderReturn, lines: StoredValue<Vec<Line>>) -> impl IntoView {
        let id = record.id.clone();
        let approve = id.clone();
        let receive = id.clone();
        let refund = id.clone();
        let cancel = id.clone();
        let confirm = RwSignal::new(false);
        let location = self.shipped.and_then(|list| {
            list.state.with(|state| {
                state
                    .as_ref()
                    .and_then(|result| result.as_ref().ok())
                    .and_then(|rows| {
                        rows.iter().find_map(|fulfillment| {
                            fulfillment
                                .items
                                .iter()
                                .any(|item| {
                                    record
                                        .lines
                                        .iter()
                                        .any(|line| line.fulfillment_item_id == item.id)
                                })
                                .then(|| fulfillment.stock_location_name.clone())
                                .flatten()
                        })
                    })
            })
        });
        let restock = location.map(|name| t("returns.restock_note").replace("{location}", &name));
        let names = lines.with_value(|lines| {
            record
                .lines
                .iter()
                .map(|line| {
                    lines
                        .iter()
                        .find(|row| row.id == line.line_item_id)
                        .map(|row| variant_label(&row.name, &row.options_text))
                        .unwrap_or_else(|| line.line_item_id.clone())
                })
                .collect::<Vec<_>>()
        });
        let pending = record.pending();
        let failed = record.failed();
        let status = record.status.clone();
        let number = record.number.clone();
        view! {
            <li class="stack tight" aria-label=number.clone()>
                <div class="spread">
                    <strong>{number.clone()}</strong>
                    <Badge status=status.clone()/>
                </div>
                {record.memo.clone().map(|memo| view! { <p class="eu-label">{memo}</p> })}
                <ul>
                    {record.lines.iter().zip(names).map(|(line, name)| view! {
                        <li class="eu-label">{format!("{} × {}", line.quantity, name)}</li>
                    }).collect_view()}
                </ul>
                <p><MoneyText amount=record.refund_total.clone() currency=record.currency.clone()/></p>
                {restock.map(|note| view! { <p class="eu-label">{note}</p> })}
                {pending.then(|| view! { <p class="banner" role="status">{t("returns.refund_pending")}</p> })}
                {failed.then(|| view! { <p class="banner" role="alert">{t("returns.refund_failed")}</p> })}
                {move || (pending && self.poll_done.get()).then(|| view! {
                    <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.refresh())>
                        {t("returns.refresh")}
                    </Button>
                })}
                {self.writable.then(|| view! {
                    <div class="actions start">
                        {(status == "requested").then(|| view! {
                            <Button disabled=self.busy on_click=Callback::new({
                                let approve = approve.clone();
                                move |_| self.send(
                                    Call::new("POST", return_path(&self.order.get_value(), &approve, "approve"), None),
                                    t("returns.approved").into(),
                                    t("returns.approve_error"),
                                    None,
                                )
                            })>
                                {t("returns.approve")}
                            </Button>
                        })}
                        {record.open_receive().then(|| view! {
                            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new({
                                let receive = receive.clone();
                                move |_| self.open(ReturnPanel::Receive(receive.clone()))
                            })>
                                {t("returns.receive")}
                            </Button>
                        })}
                        {(status == "received" && !pending && !is_zero(&record.refundable_total)).then(|| view! {
                            <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new({
                                let refund = refund.clone();
                                move |_| self.open(ReturnPanel::Refund(refund.clone()))
                            })>
                                {t("returns.refund")}
                            </Button>
                        })}
                        {matches!(status.as_str(), "requested" | "approved").then(|| view! {
                            <Button variant=ButtonVariant::Destructive disabled=self.busy on_click=Callback::new(move |_| confirm.set(true))>
                                {t("returns.cancel")}
                            </Button>
                        })}
                    </div>
                })}
                <ConfirmDialog
                    open=confirm
                    title=t("returns.cancel")
                    message=t("returns.cancel_confirm")
                    confirm_label=t("returns.cancel")
                    dismiss_label=t("returns.keep")
                    destructive=true
                    on_confirm=Callback::new({
                        let cancel = cancel.clone();
                        move |()| self.send(
                            Call::new("POST", return_path(&self.order.get_value(), &cancel, "cancel"), Some(json!({}))),
                            t("returns.canceled").into(),
                            t("returns.cancel_error"),
                            None,
                        )
                    })
                />
            </li>
        }
    }

    fn create_form(self, lines: StoredValue<Vec<Line>>) -> impl IntoView {
        let order = self.order.get_value();
        let reads_reasons = self
            .permissions
            .with_value(|permissions| permissions.can("read_settings"));
        let loaded = load_with(self.api.get_value(), move |api| {
            let order = order.clone();
            async move {
                let shipped = api::list::<Fulfillment>(
                    &api,
                    &format!("/orders/{}/fulfillments", encode(&order)),
                )
                .await?;
                let returns = api::list::<OrderReturn>(&api, &returns_path(&order)).await?;
                let reasons = if reads_reasons {
                    api::list::<ReturnReason>(&api, "/return_reasons")
                        .await
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                Ok((shipped, returns, reasons))
            }
        });
        view! {
            <div class="stack divider">
                <h3>{t("returns.create")}</h3>
                {loaded.view_as(None, t("returns.create_loading"), t("returns.create_error"), move |(shipped, returns, reasons): (Vec<Fulfillment>, Vec<OrderReturn>, Vec<ReturnReason>)| {
                    let items = returnable(&shipped, &returns, &lines.get_value());
                    if items.is_empty() {
                        return view! {
                            <p class="eu-label">{t("returns.none_yet")}</p>
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                            </div>
                        }.into_any();
                    }
                    let form = CreateReturn::new(&items);
                    if let Some(first) = items.first() {
                        focus_later(format!("return-qty-{}", first.fulfillment_item_id));
                    }
                    let reason_options = reasons.iter().map(|reason| (reason.id.clone(), reason.name.clone())).collect::<Vec<_>>();
                    let show_reason = reads_reasons && !reason_options.is_empty();
                    let rows = items.into_iter().map(|item| {
                        let value = form.qty.get_value().get(&item.fulfillment_item_id).copied().unwrap_or_else(|| RwSignal::new(item.left.to_string()));
                        let label = format!("{} {}", t("transfer.quantity_of"), item.name);
                        let left = format!("{} {}", t("returns.returnable"), item.left);
                        view! {
                            <div class="variant-field">
                                <TextField id=format!("return-qty-{}", item.fulfillment_item_id) label=label value=value kind="number" disabled=self.busy error=error_for(form.errors, item.fulfillment_item_id.clone())/>
                                <span class="eu-label num">{left}</span>
                            </div>
                        }
                    }).collect_view();
                    view! {
                        <form class="stack" aria-label=t("returns.create") novalidate on:submit=move |event| {
                            event.prevent_default();
                            if let Some(call) = form.call(&self.order.get_value()) {
                                self.send(call, t("returns.created").into(), t("returns.create_error"), Some((form.errors, form.error)));
                            }
                        }>
                            <Banner message=form.error/>
                            <p class="eu-label">{t("returns.create_help")}</p>
                            {rows}
                            {show_reason.then(|| view! {
                                <Select id="return-reason" label=t("returns.reason") value=form.reason options=Signal::from(reason_options.clone()) blank=t("returns.reason_blank") disabled=self.busy/>
                            })}
                            <TextField id="return-note" label=t("returns.note") value=form.memo disabled=self.busy/>
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                                <Button submit=true disabled=self.busy>{t("returns.create")}</Button>
                            </div>
                        </form>
                    }.into_any()
                })}
                <Show when=move || !loaded.state.with(|state| matches!(state, Some(Ok(_))))>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                    </div>
                </Show>
            </div>
        }
    }

    fn receive_form(self, id: String, lines: StoredValue<Vec<Line>>) -> impl IntoView {
        let record = self.list.state.with_untracked(|state| {
            state
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .and_then(|rows| rows.iter().find(|row| row.id == id).cloned())
        });
        view! {
            <div class="stack divider">
                <h3>{t("returns.receive")}</h3>
                {record.map(|record| {
                    let form = ReceiveReturn::new(&record);
                    let rows = record.lines.iter().filter(|line| line.received_quantity < line.quantity).map(|line| {
                        let left = line.quantity - line.received_quantity;
                        let qty = form.qty.get_value().get(&line.id).copied().unwrap();
                        let resell = form.resell.get_value().get(&line.id).copied().unwrap();
                        let name = lines.with_value(|lines| lines.iter().find(|row| row.id == line.line_item_id).map(|row| variant_label(&row.name, &row.options_text)).unwrap_or_else(|| line.line_item_id.clone()));
                        view! {
                            <div class="variant-field">
                                <TextField id=format!("receive-qty-{}", line.id) label=format!("{} {}", t("transfer.quantity_of"), name) value=qty kind="number" disabled=self.busy error=error_for(form.errors, line.id.clone())/>
                                <span class="eu-label num">{format!("{} {}", t("returns.remaining"), left)}</span>
                                <label class="check">
                                    <input type="checkbox" prop:checked=move || resell.get() on:change=move |event| resell.set(event_target_checked(&event)) disabled=move || self.busy.get()/>
                                    <span>{t("returns.resellable")}</span>
                                </label>
                            </div>
                        }
                    }).collect_view();
                    let id = record.id.clone();
                    view! {
                        <form class="stack" aria-label=t("returns.receive") novalidate on:submit=move |event| {
                            event.prevent_default();
                            if let Some(call) = form.call(&self.order.get_value(), &id) {
                                self.send(call, t("returns.received").into(), t("returns.receive_error"), Some((form.errors, form.error)));
                            }
                        }>
                            <Banner message=form.error/>
                            <p class="eu-label">{t("returns.receive_help")}</p>
                            {rows}
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                                <Button submit=true disabled=self.busy>{t("returns.receive")}</Button>
                            </div>
                        </form>
                    }
                })}
            </div>
        }
    }

    fn refund_form(self, id: String, order: StoredValue<Order>) -> impl IntoView {
        let record = self.list.state.with_untracked(|state| {
            state
                .as_ref()
                .and_then(|result| result.as_ref().ok())
                .and_then(|rows| rows.iter().find(|row| row.id == id).cloned())
        });
        let customer = load_with(self.api.get_value(), {
            let permissions = self.permissions;
            move |api| {
                let order = order.get_value();
                let permissions = permissions.get_value();
                async move { order_has_customer(&api, &permissions, &order).await }
            }
        });
        view! {
            <div class="stack divider">
                <h3>{t("returns.refund")}</h3>
                {customer.view_as(None, t("returns.refund_loading"), t("returns.refund_error"), move |has_customer: bool| {
                    let Some(record) = record.clone() else { return ().into_any() };
                    let form = RefundReturn::new(&record);
                    let confirm = RwSignal::new(false);
                    let confirm_text = RwSignal::new(String::new());
                    let amount = form.amount;
                    let method = form.method;
                    let currency = record.currency.clone();
                    let refundable = format_money(&record.refundable_total, &currency);
                    let help = t("returns.refund_help").replace("{refundable}", &refundable);
                    let id = record.id.clone();
                    view! {
                        <form class="stack" aria-label=t("returns.refund") novalidate on:submit={
                            let record = record.clone();
                            let currency = currency.clone();
                            move |event| {
                                event.prevent_default();
                                if let Some(checked) = form.check(&record) {
                                    let way = if method.get_untracked() == "store_credit" {
                                        t("returns.store_credit")
                                    } else {
                                        t("returns.original")
                                    };
                                    confirm_text.set(
                                        t("returns.refund_confirm")
                                            .replace("{amount}", &format_money(&checked, &currency))
                                            .replace("{original payment / store credit}", way),
                                    );
                                    confirm.set(true);
                                }
                            }
                        }>
                            <Banner message=form.error/>
                            <p class="eu-label">{help}</p>
                            <TextField id="return-refund-amount" label=t("order.amount") value=amount disabled=self.busy error=error_for(form.errors, "amount")/>
                            {has_customer.then(|| view! {
                                <Choices name="return-refund-method" legend=t("returns.method") value=method choices=vec![("original_payment", t("returns.original")), ("store_credit", t("returns.store_credit"))] disabled=self.busy/>
                            })}
                            <div class="actions">
                                <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                                <Button submit=true disabled=self.busy>{t("returns.refund")}</Button>
                            </div>
                        </form>
                        {move || view! {
                            <ConfirmDialog
                                open=confirm
                                title=t("returns.refund")
                                message=confirm_text.get()
                                confirm_label=t("returns.refund")
                                dismiss_label=t("returns.hold")
                                destructive=true
                                on_confirm=Callback::new({
                                    let id = id.clone();
                                    let record = record.clone();
                                    move |()| {
                                        if let Some(call) = form.call(&self.order.get_value(), &id, &record) {
                                            self.send(call, t("returns.refunded").into(), t("returns.refund_error"), Some((form.errors, form.error)));
                                        }
                                    }
                                })
                            />
                        }}
                    }.into_any()
                })}
                <Show when=move || !customer.state.with(|state| matches!(state, Some(Ok(_))))>
                    <div class="actions">
                        <Button variant=ButtonVariant::Outline disabled=self.busy on_click=Callback::new(move |_| self.panel.set(None))>{t("common.close_form")}</Button>
                    </div>
                </Show>
            </div>
        }
    }
}

#[derive(Clone, Copy)]
pub struct CreateReturn {
    qty: StoredValue<std::collections::BTreeMap<String, RwSignal<String>>>,
    reason: RwSignal<String>,
    memo: RwSignal<String>,
    errors: RwSignal<Fields>,
    error: RwSignal<Option<String>>,
}

impl CreateReturn {
    pub fn new(items: &[Returnable]) -> Self {
        Self {
            qty: StoredValue::new(
                items
                    .iter()
                    .map(|item| {
                        (
                            item.fulfillment_item_id.clone(),
                            RwSignal::new(item.left.to_string()),
                        )
                    })
                    .collect(),
            ),
            reason: RwSignal::new(String::new()),
            memo: RwSignal::new(String::new()),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn call(self, order: &str) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut items = Vec::new();
        let mut found = Fields::new();
        self.qty.with_value(|qty| {
            for (id, value) in qty {
                match whole(&value.get_untracked()) {
                    Some(quantity) if quantity >= 0 => {
                        if quantity > 0 {
                            items.push(json!({ "fulfillment_item_id": id, "quantity": quantity }));
                        }
                    }
                    _ => {
                        found.insert(id.clone(), t("returns.quantity_invalid").into());
                    }
                }
            }
        });
        if items.is_empty() && found.is_empty() {
            self.error.set(Some(t("returns.nothing").into()));
            return None;
        }
        if invalid(self.errors, self.error, found, t("returns.create_error")) {
            return None;
        }
        let reason = self.reason.get_untracked();
        Some(Call::new(
            "POST",
            returns_path(order),
            Some(json!({
                "items": items,
                "reason_id": optional(&reason),
                "memo": optional(&self.memo.get_untracked()),
            })),
        ))
    }
}

#[derive(Clone, Copy)]
pub struct ReceiveReturn {
    qty: StoredValue<std::collections::BTreeMap<String, RwSignal<String>>>,
    resell: StoredValue<std::collections::BTreeMap<String, RwSignal<bool>>>,
    left: StoredValue<std::collections::BTreeMap<String, i32>>,
    errors: RwSignal<Fields>,
    error: RwSignal<Option<String>>,
}

impl ReceiveReturn {
    pub fn new(record: &OrderReturn) -> Self {
        let open: Vec<_> = record
            .lines
            .iter()
            .filter(|line| line.received_quantity < line.quantity)
            .collect();
        Self {
            qty: StoredValue::new(
                open.iter()
                    .map(|line| {
                        (
                            line.id.clone(),
                            RwSignal::new((line.quantity - line.received_quantity).to_string()),
                        )
                    })
                    .collect(),
            ),
            resell: StoredValue::new(
                open.iter()
                    .map(|line| (line.id.clone(), RwSignal::new(true)))
                    .collect(),
            ),
            left: StoredValue::new(
                open.iter()
                    .map(|line| (line.id.clone(), line.quantity - line.received_quantity))
                    .collect(),
            ),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn call(self, order: &str, id: &str) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let mut items = Vec::new();
        let mut found = Fields::new();
        self.qty.with_value(|qty| {
            self.left.with_value(|left| {
                self.resell.with_value(|resell| {
                    for (line, value) in qty {
                        let max = left.get(line).copied().unwrap_or(0);
                        match whole(&value.get_untracked()) {
                            Some(quantity) if (0..=max).contains(&quantity) => {
                                if quantity > 0 {
                                    items.push(json!({
                                        "line_id": line,
                                        "quantity": quantity,
                                        "resellable": resell.get(line).is_none_or(|flag| flag.get_untracked()),
                                    }));
                                }
                            }
                            _ => {
                                found.insert(line.clone(), t("fulfillment.quantity_invalid").replace("{max}", &max.to_string()));
                            }
                        }
                    }
                });
            });
        });
        if items.is_empty() && found.is_empty() {
            self.error.set(Some(t("returns.receive_nothing").into()));
            return None;
        }
        if invalid(self.errors, self.error, found, t("returns.receive_error")) {
            return None;
        }
        Some(Call::new(
            "POST",
            return_path(order, id, "receive"),
            Some(json!({ "items": items })),
        ))
    }
}

#[derive(Clone, Copy)]
pub struct RefundReturn {
    pub amount: RwSignal<String>,
    pub method: RwSignal<&'static str>,
    errors: RwSignal<Fields>,
    error: RwSignal<Option<String>>,
}

impl RefundReturn {
    pub fn new(record: &OrderReturn) -> Self {
        Self {
            amount: RwSignal::new(record.refundable_total.clone()),
            method: RwSignal::new("original_payment"),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
        }
    }

    pub fn check(self, record: &OrderReturn) -> Option<String> {
        self.errors.set(Fields::new());
        self.error.set(None);
        match amount_like(&self.amount.get_untracked(), &record.refundable_total) {
            Some(amount) if compare(&amount, &record.refundable_total).is_le() => Some(amount),
            Some(_) => {
                self.errors.set(Fields::from([(
                    "amount".into(),
                    t("returns.refund_exceeds").into(),
                )]));
                self.error.set(Some(t("returns.refund_error").into()));
                None
            }
            None => {
                self.errors.set(Fields::from([(
                    "amount".into(),
                    t("payment.amount_invalid").into(),
                )]));
                self.error.set(Some(t("returns.refund_error").into()));
                None
            }
        }
    }

    pub fn call(self, order: &str, id: &str, record: &OrderReturn) -> Option<Call> {
        let amount = self.check(record)?;
        Some(Call::new(
            "POST",
            return_path(order, id, "refund"),
            Some(json!({ "amount": amount, "refund_method": self.method.get_untracked() })),
        ))
    }
}
