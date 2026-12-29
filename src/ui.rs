use std::collections::BTreeMap;

use ecom_dashboard_core::ClientError;
use ecom_ui::{ErrorState, Skeleton, TableSkeleton};
use leptos::prelude::*;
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
            _ => t("error.load").into(),
        };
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
        let state = RwSignal::new(None);
        let attempt = RwSignal::new(0u32);
        Effect::new(move |_| {
            let current = attempt.get();
            let pending = fetch();
            state.set(None);
            spawn_local(async move {
                let result = pending.await;
                if attempt.try_get_untracked() == Some(current) {
                    state.try_set(Some(result));
                }
            });
        });
        Self { state, attempt }
    }

    pub fn reload(&self) {
        self.attempt.try_update(|n| *n += 1);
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
