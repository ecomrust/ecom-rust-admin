use std::collections::BTreeMap;

use ecom_dashboard_core::ClientError;
use ecom_ui::{ErrorState, Skeleton, TableSkeleton, format_money};
use leptos::prelude::*;
use leptos::reactive::owner::WeakOwner;
use leptos::task::spawn_local;
use serde::Deserialize;

use crate::locale::t;

pub type Fields = BTreeMap<String, String>;

/// Inline messages from `error.fields`, whatever the status.
pub fn field_errors(err: &ClientError) -> Fields {
    match err {
        ClientError::Api { fields, .. } => fields
            .iter()
            .filter(|(_, messages)| !messages.is_empty())
            .map(|(field, messages)| (field.clone(), messages.join(", ")))
            .collect(),
        _ => Fields::new(),
    }
}

/// The banner text for a failed write, followed by any field errors no input shows.
pub fn write_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let fields = field_errors(err);
    if fields.is_empty() {
        return match err {
            ClientError::Api {
                status, message, ..
            } if *status < 500 && *status != 401 => {
                format!("{banner} ({message})")
            }
            ClientError::Api { status: 401, .. } => t("error.session").into(),
            _ => t("error.write").into(),
        };
    }
    fields
        .iter()
        .filter(|(field, _)| !shown.contains(&field.as_str()))
        .fold(banner.to_owned(), |out, (field, message)| {
            format!("{out} {field}: {message}.")
        })
}

/// The banner text for a failed write, preferring the copy for a known error code.
pub fn known_error(
    err: &ClientError,
    known: &[(&str, &str)],
    banner: &str,
    shown: &[&str],
) -> String {
    if let Some((_, copy)) = known.iter().find(|(code, _)| *code == err.code()) {
        return (*copy).into();
    }
    if err.status() == Some(401) {
        return t("error.session").into();
    }
    let fields = field_errors(err);
    if fields.is_empty() && err.status().is_some_and(|status| status < 500) {
        return write_error(err, banner, shown);
    }
    fields
        .iter()
        .filter(|(field, _)| !shown.contains(&field.as_str()))
        .fold(banner.to_owned(), |out, (field, message)| {
            format!("{out} {field}: {message}.")
        })
}

pub fn error_for(fields: RwSignal<Fields>, key: impl Into<String>) -> Signal<Option<String>> {
    let key = key.into();
    Signal::derive(move || fields.with(|fields| fields.get(&key).cloned()))
}

/// A page-local load. Abandoned pages drop late answers, so nothing crosses stores.
pub struct Load<T: Send + Sync + 'static> {
    pub state: RwSignal<Option<Result<T, ClientError>>>,
    attempt: RwSignal<u32>,
    run: StoredValue<u64>,
}

impl<T: Send + Sync + 'static> Clone for Load<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T: Send + Sync + 'static> Copy for Load<T> {}

impl<T: Send + Sync + 'static> Load<T> {
    pub fn new<F, Fut>(fetch: F) -> Self
    where
        F: Fn() -> Fut + 'static,
        Fut: Future<Output = Result<T, ClientError>> + 'static,
    {
        let load = Self::idle();
        Effect::new(move |_| {
            load.attempt.track();
            let pending = fetch();
            spawn_local(load.start(pending));
        });
        load
    }

    pub fn idle() -> Self {
        Self {
            state: RwSignal::new(None),
            attempt: RwSignal::new(0),
            run: StoredValue::new(0),
        }
    }

    /// Starts a load now. Only the latest started load may store its answer.
    pub fn start(
        self,
        pending: impl Future<Output = Result<T, ClientError>>,
    ) -> impl Future<Output = ()> {
        let run = self.run.get_value() + 1;
        self.run.set_value(run);
        self.state.set(None);
        async move {
            let result = pending.await;
            if self.run.try_get_value() == Some(run) {
                self.state.try_set(Some(result));
            }
        }
    }

    /// Shows a value fetched elsewhere and drops any load still in flight.
    pub fn replace(&self, value: Result<T, ClientError>) {
        self.run.try_update_value(|run| *run += 1);
        self.state.try_set(Some(value));
    }

    pub fn reload(&self) {
        self.attempt.try_update(|n| *n += 1);
    }

    /// Reloads a paged list from its first page.
    pub fn restart(&self, cursor: RwSignal<Option<String>>) {
        if cursor.try_with_untracked(Option::is_some) == Some(true) {
            cursor.try_set(None);
        } else {
            self.reload();
        }
    }

    /// Renders `view` once loaded, with the shared skeleton and error states.
    pub fn view<V: IntoView + 'static>(
        self,
        columns: Option<usize>,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        move || match self.state.get() {
            None => match columns {
                Some(columns) => view! { <TableSkeleton columns=columns/> }.into_any(),
                None => skeleton(),
            },
            Some(Err(_)) => view! {
                <ErrorState
                    message=t("error.load")
                    on_retry=Callback::new(move |()| self.reload())
                />
            }
            .into_any(),
            Some(Ok(value)) => view(value).into_any(),
        }
    }

    /// Like [`Load::view`], with the element's own loading and error copy.
    pub fn view_as<V: IntoView + 'static>(
        self,
        columns: Option<usize>,
        loading: impl Into<String>,
        error: impl Into<String>,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        self.render(columns, loading.into(), error.into(), false, view)
    }

    /// Like [`Load::view_as`] for one record, showing not-found when it is missing.
    pub fn record_as<V: IntoView + 'static>(
        self,
        loading: impl Into<String>,
        error: impl Into<String>,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        self.render(None, loading.into(), error.into(), true, view)
    }

    fn render<V: IntoView + 'static>(
        self,
        columns: Option<usize>,
        loading: String,
        error: String,
        record: bool,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        move || match self.state.get() {
            None => {
                let placeholder = match columns {
                    Some(columns) => view! { <TableSkeleton columns=columns/> }.into_any(),
                    None => view! {
                        <div class="eu-card">
                            <Skeleton/>
                            <Skeleton/>
                            <Skeleton/>
                        </div>
                    }
                    .into_any(),
                };
                let loading = loading.clone();
                let label = loading.clone();
                view! {
                    <div class="stack tight" role="status" aria-busy="true" aria-label=label>
                        <p class="eu-label">{loading}</p>
                        <div aria-hidden="true">{placeholder}</div>
                    </div>
                }
                .into_any()
            }
            // A malformed id in the address is answered with 400.
            Some(Err(err)) if record && matches!(err.status(), Some(400 | 404)) => {
                view! { <p class="eu-empty">{t("common.not_found")}</p> }.into_any()
            }
            Some(Err(_)) => {
                let error = error.clone();
                view! {
                    <ErrorState message=error on_retry=Callback::new(move |()| self.reload())/>
                }
                .into_any()
            }
            Some(Ok(value)) => view(value).into_any(),
        }
    }
}

/// Moves through a cursor-paged list.
#[component]
pub fn Pager(cursor: RwSignal<Option<String>>, next: Option<String>) -> impl IntoView {
    let paged = cursor.with_untracked(Option::is_some);
    (paged || next.is_some()).then(|| {
        view! {
            <div class="actions" role="group" aria-label=t("pager.label")>
                {paged.then(|| view! {
                    <ecom_ui::Button
                        variant=ecom_ui::ButtonVariant::Outline
                        on_click=Callback::new(move |_| cursor.set(None))
                    >
                        {t("pager.first")}
                    </ecom_ui::Button>
                })}
                {next.map(|next| view! {
                    <ecom_ui::Button
                        variant=ecom_ui::ButtonVariant::Outline
                        on_click=Callback::new(move |_| cursor.set(Some(next.clone())))
                    >
                        {t("pager.next")}
                    </ecom_ui::Button>
                })}
            </div>
        }
    })
}

/// A labelled native select over `(value, label)` options.
#[component]
pub fn Select(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    value: RwSignal<String>,
    #[prop(into)] options: Signal<Vec<(String, String)>>,
    #[prop(into)] blank: String,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
    #[prop(optional)] on_change: Option<Callback<()>>,
) -> impl IntoView {
    let select_id = id.clone();
    view! {
        <Field id=id label=label error=error>
            <select
                class="eu-input"
                id=select_id.clone()
                disabled=move || disabled.get()
                aria-invalid=move || error.with(Option::is_some).then_some("true")
                aria-describedby={
                    let select_id = select_id.clone();
                    move || error.with(Option::is_some).then(|| format!("{select_id}-error"))
                }
                on:change=move |event| {
                    value.set(event_target_value(&event));
                    if let Some(on_change) = on_change {
                        on_change.run(());
                    }
                }
            >
                <option value="" prop:selected=move || value.with(String::is_empty)>{blank}</option>
                {move || {
                    options
                        .get()
                        .into_iter()
                        .map(|(key, name)| {
                            let own = key.clone();
                            view! {
                                <option value=key prop:selected=move || value.with(|v| *v == own)>
                                    {name}
                                </option>
                            }
                        })
                        .collect_view()
                }}
            </select>
        </Field>
    }
}

/// A labelled radio group over `(value, label)` choices.
#[component]
pub fn Choices(
    #[prop(into)] name: String,
    #[prop(into)] legend: String,
    value: RwSignal<String>,
    choices: Vec<(String, String)>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
) -> impl IntoView {
    let group = name.clone();
    view! {
        <fieldset
            class="plain"
            disabled=move || disabled.get()
            aria-invalid=move || error.with(Option::is_some).then_some("true")
            aria-describedby={
                let group = group.clone();
                move || error.with(Option::is_some).then(|| format!("{group}-error"))
            }
        >
            <legend class="small">{legend}</legend>
            <div class="checks">
                {choices
                    .into_iter()
                    .map(|(choice, label)| {
                        let checked = choice.clone();
                        let picked = choice.clone();
                        view! {
                            <label class="check">
                                <input
                                    type="radio"
                                    name=name.clone()
                                    value=choice
                                    prop:checked=move || value.get() == checked
                                    on:change=move |_| value.set(picked.clone())
                                />
                                <span>{label}</span>
                            </label>
                        }
                    })
                    .collect_view()}
            </div>
            {{
                let group = group.clone();
                move || {
                    let group = group.clone();
                    error.get().map(|message| {
                        view! {
                            <p class="eu-field-error" id=format!("{group}-error") role="alert">
                                {message}
                            </p>
                        }
                    })
                }
            }}
        </fieldset>
    }
}

/// A single labelled checkbox inside a fieldset.
#[component]
pub fn Checkbox(
    #[prop(into)] legend: String,
    #[prop(into)] label: String,
    value: RwSignal<bool>,
    #[prop(optional, into)] disabled: Signal<bool>,
) -> impl IntoView {
    view! {
        <fieldset class="plain" disabled=move || disabled.get()>
            <legend class="small">{legend}</legend>
            <div class="checks">
                <label class="check">
                    <input
                        type="checkbox"
                        prop:checked=move || value.get()
                        on:change=move |event| value.set(event_target_checked(&event))
                    />
                    <span>{label}</span>
                </label>
            </div>
        </fieldset>
    }
}

pub fn skeleton() -> AnyView {
    let card = || {
        view! {
            <div class="eu-card">
                <Skeleton/>
                <Skeleton/>
                <Skeleton/>
            </div>
        }
    };
    view! {
        <div class="stack" role="status" aria-busy="true" aria-label=t("common.loading")>
            {card()}
            {card()}
        </div>
    }
    .into_any()
}

#[component]
pub fn Banner(
    message: RwSignal<Option<String>>,
    #[prop(optional)] tone: &'static str,
) -> impl IntoView {
    move || {
        message.get().map(|message| {
            view! {
                <p
                    class="banner"
                    data-tone=tone
                    role=if tone == "success" { "status" } else { "alert" }
                >
                    {message}
                </p>
            }
        })
    }
}

#[component]
pub fn Badge(#[prop(into)] status: String) -> impl IntoView {
    let tone = matches!(
        status.as_str(),
        "active"
            | "placed"
            | "completed"
            | "paid"
            | "shipped"
            | "fulfilled"
            | "delivered"
            | "received"
            | "refunded"
            | "sent"
            | "succeeded"
    )
    .then_some("success");
    view! { <span class="eu-badge" data-tone=tone>{status}</span> }
}

#[component]
pub fn EmptyState(
    heading: &'static str,
    body: &'static str,
    #[prop(optional)] children: Option<Children>,
) -> impl IntoView {
    view! {
        <div class="eu-empty eu-card">
            <h2>{heading}</h2>
            <p class="muted">{body}</p>
            {children.map(|children| children())}
        </div>
    }
}

#[component]
pub fn Card(#[prop(into)] title: String, children: Children) -> impl IntoView {
    view! {
        <section class="eu-card" aria-label=title.clone()>
            <h2>{title.clone()}</h2>
            {children()}
        </section>
    }
}

#[component]
pub fn LinkButton(
    href: String,
    label: &'static str,
    #[prop(optional)] outline: bool,
) -> impl IntoView {
    view! {
        <a
            class="eu-button"
            data-variant=if outline { "outline" } else { "default" }
            href=href
        >
            {label}
        </a>
    }
}

/// A labelled native select or textarea, which ecom-ui does not provide.
#[component]
pub fn Field(
    #[prop(into)] id: String,
    #[prop(into)] label: String,
    #[prop(optional, into)] error: Signal<Option<String>>,
    children: Children,
) -> impl IntoView {
    let error_id = format!("{id}-error");
    view! {
        <div class="eu-field">
            <label for=id>{label}</label>
            {children()}
            {move || {
                error
                    .get()
                    .map(|message| {
                        view! {
                            <p class="eu-field-error" id=error_id.clone() role="alert">
                                {message}
                            </p>
                        }
                    })
            }}
        </div>
    }
}

/// Formats an RFC 3339 timestamp in the store's time zone.
pub fn date(value: &str, timezone: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        use leptos::wasm_bindgen::JsCast;
        use web_sys::js_sys::{Array, Date, Function, Object, Reflect, global};
        let format = || {
            let parsed = Date::new(&value.into());
            if parsed.get_time().is_nan() {
                return None;
            }
            let options = Object::new();
            for (key, setting) in [
                ("timeZone", timezone),
                ("dateStyle", "medium"),
                ("timeStyle", "short"),
            ] {
                Reflect::set(&options, &key.into(), &setting.into()).ok()?;
            }
            let intl = Reflect::get(&global(), &"Intl".into()).ok()?;
            let constructor: Function = Reflect::get(&intl, &"DateTimeFormat".into())
                .ok()?
                .dyn_into()
                .ok()?;
            let formatter =
                Reflect::construct(&constructor, &Array::of2(&"en".into(), &options)).ok()?;
            let render: Function = Reflect::get(&formatter, &"format".into())
                .ok()?
                .dyn_into()
                .ok()?;
            render.call1(&formatter, &parsed).ok()?.as_string()
        };
        format().unwrap_or_else(|| value.into())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = timezone;
        value.into()
    }
}

#[component]
pub fn CopyButton(value: String, label: &'static str) -> impl IntoView {
    let copied = RwSignal::new(false);
    let copy = Callback::new(move |_| {
        #[cfg(target_arch = "wasm32")]
        {
            let navigator = window().navigator();
            let clipboard = web_sys::js_sys::Reflect::get(&navigator, &"clipboard".into());
            // Insecure origins expose no clipboard.
            if !clipboard.is_ok_and(|c| c.is_object()) {
                return;
            }
            let _ = navigator.clipboard().write_text(&value);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = &value;
        copied.set(true);
    });
    view! {
        <ecom_ui::Button variant=ecom_ui::ButtonVariant::Outline class="copy" on_click=copy>
            {move || if copied.get() { t("common.copied") } else { label }}
        </ecom_ui::Button>
    }
}

/// An identifier on one line with a control that copies it.
#[component]
pub fn Copyable(value: String, label: &'static str) -> impl IntoView {
    view! {
        <span class="copyable">
            <span class="identifier" title=value.clone()>
                {value.clone()}
            </span>
            <CopyButton value=value label=label/>
        </span>
    }
}

/// Page title on the left with actions on the right.
#[component]
pub fn Header(title: &'static str, #[prop(optional)] children: Option<Children>) -> impl IntoView {
    view! {
        <header class="page-header">
            <h1>{title}</h1>
            <div class="actions">{children.map(|children| children())}</div>
        </header>
    }
}

/// Creates signals for rows added from handlers under the scope that holds them,
/// so hiding the button that added a row does not dispose it.
#[derive(Clone, Copy)]
pub struct Rows(StoredValue<Option<WeakOwner>>);

impl Rows {
    pub fn here() -> Self {
        Self(StoredValue::new(
            Owner::current().map(|owner| owner.downgrade()),
        ))
    }

    pub fn make<T>(self, make: impl FnOnce() -> T) -> T {
        match self
            .0
            .with_value(|owner| owner.as_ref().and_then(WeakOwner::upgrade))
        {
            Some(owner) => owner.with(make),
            None => make(),
        }
    }
}

/// Runs a write from an event handler. The future is polled once right away, so it
/// reads the form before a later navigation can dispose it, then finishes in the background.
pub fn spawn_write(write: impl Future<Output = ()> + 'static) {
    let mut write = Box::pin(write);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    if write.as_mut().poll(&mut cx).is_pending() {
        spawn_local(write);
    }
}

/// Applies a saved value unless the user changed the field while it was saving.
pub fn settle<T>(signal: RwSignal<T>, sent: &T, saved: T)
where
    T: PartialEq + Send + Sync + 'static,
{
    signal.try_update(|current| {
        if current == sent {
            *current = saved;
        }
    });
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Adjustment {
    pub label: String,
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TaxLine {
    pub name: String,
    pub amount: String,
    pub included: bool,
}

/// The typed lines and balances a purchase detail carries beside its totals.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Adjustments {
    pub discount_total: String,
    pub fee_total: String,
    pub included_tax_total: String,
    pub additional_tax_total: String,
    pub amount_due: String,
    #[serde(default)]
    pub gift_card_total: String,
    #[serde(default)]
    pub store_credit_total: String,
    pub discounts: Vec<Adjustment>,
    pub fees: Vec<Adjustment>,
    pub tax_lines: Vec<TaxLine>,
}

/// One row above the total. A discount's amount is a magnitude taken off.
#[derive(Debug, Clone, PartialEq)]
pub struct TotalRow {
    pub label: String,
    pub amount: String,
    pub discount: bool,
}

/// The typed totals contract: rows that sum to the total, then what follows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Totals {
    pub currency: String,
    pub rows: Vec<TotalRow>,
    pub total: String,
    pub included_tax: Option<String>,
    pub gift_card: Option<String>,
    pub store_credit: Option<String>,
    pub amount_due: Option<String>,
    pub plain: bool,
}

impl Totals {
    pub fn new(currency: &str, items: &str, delivery: &str, total: &str, a: &Adjustments) -> Self {
        use crate::orders::is_zero;
        let some = |amount: &str| (!is_zero(amount)).then(|| amount.to_owned());
        let row = |label: &str, amount: &str, discount: bool| TotalRow {
            label: label.into(),
            amount: amount.into(),
            discount,
        };
        // A purchase stored before typed lines keeps its aggregate rows.
        let lines = |lines: &[Adjustment], label: &str, sum: &str, discount: bool| {
            if lines.is_empty() {
                return some(sum)
                    .map(|s| row(label, &s, discount))
                    .into_iter()
                    .collect();
            }
            lines
                .iter()
                .map(|l| row(&l.label, &l.amount, discount))
                .collect::<Vec<_>>()
        };
        let mut rows = vec![row(t("order.subtotal"), items, false)];
        rows.extend(lines(
            &a.discounts,
            t("order.discount"),
            &a.discount_total,
            true,
        ));
        rows.extend(lines(&a.fees, t("order.fee"), &a.fee_total, false));
        if !is_zero(delivery) {
            rows.push(row(t("order.delivery"), delivery, false));
        }
        let taxes: Vec<Adjustment> = a
            .tax_lines
            .iter()
            .filter(|l| !l.included)
            .map(|l| Adjustment {
                label: l.name.clone(),
                amount: l.amount.clone(),
            })
            .collect();
        rows.extend(lines(
            &taxes,
            t("order.tax"),
            &a.additional_tax_total,
            false,
        ));
        Self {
            currency: currency.into(),
            plain: rows.len() == 1 + usize::from(!is_zero(delivery))
                && is_zero(&a.included_tax_total),
            rows,
            total: total.into(),
            included_tax: some(&a.included_tax_total),
            gift_card: some(&a.gift_card_total),
            store_credit: some(&a.store_credit_total),
            amount_due: some(&a.amount_due),
        }
    }

    pub fn view(self) -> impl IntoView + use<> {
        let currency = self.currency;
        let money = move |amount: &str| format_money(amount, &currency);
        let line = |label: String, amount: String, class: Option<&'static str>| {
            view! {
                <div class=class>
                    <dt class="breakable">{label}</dt>
                    <dd><span class="eu-money">{amount}</span></dd>
                </div>
            }
        };
        let rows = self
            .rows
            .into_iter()
            .map(|r| {
                let amount = money(&r.amount);
                line(
                    r.label,
                    if r.discount {
                        format!("−{amount}")
                    } else {
                        amount
                    },
                    None,
                )
            })
            .collect_view();
        let included = self
            .included_tax
            .map(|a| t("order.included_tax").replace("{amount}", &money(&a)));
        let gift = self.gift_card.map(|a| money(&a));
        let credit = self.store_credit.map(|a| money(&a));
        let due = self.amount_due.map(|a| money(&a));
        view! {
            <dl class="totals">
                {rows}
                {line(t("order.total").into(), money(&self.total), Some("sum"))}
            </dl>
            {included.map(|note| view! { <p class="eu-label">{note}</p> })}
            {(gift.is_some() || credit.is_some() || due.is_some()).then(|| view! {
                <dl class="totals">
                    {gift.map(|gift| line(t("order.gift_card_applied").into(), gift, None))}
                    {credit.map(|credit| line(t("order.store_credit_applied").into(), credit, None))}
                    {due.map(|due| line(t("order.amount_due").into(), due, None))}
                </dl>
            })}
            {self.plain.then(|| view! { <p class="eu-label">{t("order.totals_empty")}</p> })}
        }
    }
}
