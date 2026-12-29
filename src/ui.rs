use std::collections::BTreeMap;

use ecom_dashboard_core::ClientError;
use ecom_ui::{ErrorState, Skeleton, TableSkeleton};
use leptos::prelude::*;
use leptos::reactive::owner::WeakOwner;
use leptos::task::spawn_local;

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
    keep: StoredValue<bool>,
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
            let keep = load.keep.get_value();
            load.keep.set_value(false);
            spawn_local(load.begin(pending, keep));
        });
        load
    }

    pub fn idle() -> Self {
        Self {
            state: RwSignal::new(None),
            attempt: RwSignal::new(0),
            run: StoredValue::new(0),
            keep: StoredValue::new(false),
        }
    }

    /// Starts a load now. Only the latest started load may store its answer.
    pub fn start(
        self,
        pending: impl Future<Output = Result<T, ClientError>>,
    ) -> impl Future<Output = ()> {
        self.begin(pending, false)
    }

    /// Like [`Load::start`], but keeps a loaded value on screen until the answer arrives.
    pub fn refresh_with(
        self,
        pending: impl Future<Output = Result<T, ClientError>>,
    ) -> impl Future<Output = ()> {
        self.begin(pending, true)
    }

    fn begin(
        self,
        pending: impl Future<Output = Result<T, ClientError>>,
        keep: bool,
    ) -> impl Future<Output = ()> {
        let run = self.run.get_value() + 1;
        self.run.set_value(run);
        if !(keep && self.state.with_untracked(|s| matches!(s, Some(Ok(_))))) {
            self.state.set(None);
        }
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
        self.keep.try_set_value(false);
        self.attempt.try_update(|n| *n += 1);
    }

    /// Reloads while still showing the current value.
    pub fn refresh(&self) {
        self.keep.try_set_value(true);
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
        loading: &'static str,
        error: &'static str,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        self.render(columns, loading, error, false, view)
    }

    /// Like [`Load::view_as`] for one record, showing not-found when it is missing.
    pub fn record_as<V: IntoView + 'static>(
        self,
        loading: &'static str,
        error: &'static str,
        view: impl Fn(T) -> V + Send + Sync + 'static,
    ) -> impl IntoView
    where
        T: Clone,
    {
        self.render(None, loading, error, true, view)
    }

    fn render<V: IntoView + 'static>(
        self,
        columns: Option<usize>,
        loading: &'static str,
        error: &'static str,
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
                view! {
                    <div class="stack tight" role="status" aria-busy="true" aria-label=loading>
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
            Some(Err(_)) => view! {
                <ErrorState message=error on_retry=Callback::new(move |()| self.reload())/>
            }
            .into_any(),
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
    id: &'static str,
    label: &'static str,
    value: RwSignal<String>,
    #[prop(into)] options: Signal<Vec<(String, String)>>,
    blank: &'static str,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
    #[prop(optional)] on_change: Option<Callback<()>>,
) -> impl IntoView {
    view! {
        <Field id=id label=label error=error>
            <select
                class="eu-input"
                id=id
                disabled=move || disabled.get()
                aria-invalid=move || error.with(Option::is_some).then_some("true")
                aria-describedby=move || error.with(Option::is_some).then(|| format!("{id}-error"))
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
    name: &'static str,
    legend: &'static str,
    value: RwSignal<&'static str>,
    choices: Vec<(&'static str, &'static str)>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
) -> impl IntoView {
    view! {
        <fieldset
            class="plain"
            disabled=move || disabled.get()
            aria-invalid=move || error.with(Option::is_some).then_some("true")
            aria-describedby=move || error.with(Option::is_some).then(|| format!("{name}-error"))
        >
            <legend class="small">{legend}</legend>
            <div class="checks">
                {choices
                    .into_iter()
                    .map(|(choice, label)| {
                        view! {
                            <label class="check">
                                <input
                                    type="radio"
                                    name=name
                                    value=choice
                                    prop:checked=move || value.get() == choice
                                    on:change=move |_| value.set(choice)
                                />
                                <span>{label}</span>
                            </label>
                        }
                    })
                    .collect_view()}
            </div>
            {move || {
                error
                    .get()
                    .map(|message| {
                        view! {
                            <p class="eu-field-error" id=format!("{name}-error") role="alert">
                                {message}
                            </p>
                        }
                    })
            }}
        </fieldset>
    }
}

/// A single labelled checkbox inside a fieldset.
#[component]
pub fn Checkbox(
    legend: &'static str,
    label: &'static str,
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
pub fn Card(title: &'static str, children: Children) -> impl IntoView {
    view! {
        <section class="eu-card" aria-label=title>
            <h2>{title}</h2>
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
