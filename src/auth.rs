use crate::ui::spawn_write;
use ecom_dashboard_core::{AdminClient, Country, RouteCtx, SessionState, SetupRequest, store_href};
use ecom_ui::{Button, TextField};
use leptos::prelude::*;

use crate::locale::t;
use crate::ui::{Banner, Field, Fields, Load, error_for, field_errors, write_error};

#[derive(Clone, Copy, Default)]
pub struct LoginForm {
    pub email: RwSignal<String>,
    pub password: RwSignal<String>,
    pub error: RwSignal<Option<String>>,
}

impl LoginForm {
    /// Signs in. The shell then follows `?next=`.
    pub async fn submit(self, client: &AdminClient) -> bool {
        self.error.set(None);
        let email = self.email.get_untracked().trim().to_owned();
        let password = self.password.get_untracked();
        match client.login(&email, &password).await {
            Ok(()) => {
                self.password.try_set(String::new());
                true
            }
            Err(err) => {
                let message = match err.status() {
                    Some(401 | 422) => t("login.error"),
                    _ => t("error.sign_in"),
                };
                self.error.try_set(Some(message.into()));
                false
            }
        }
    }
}

pub fn login_page(ctx: RouteCtx) -> impl IntoView {
    let form = LoginForm::default();
    let busy = RwSignal::new(false);
    let needs_setup = ctx.client.setup_required();
    let client = StoredValue::new(ctx.client);
    view! {
        <div class="entry">
            <h1>{t("login.heading")}</h1>
            {needs_setup.then(|| view! { <p class="banner" role="status">{t("login.setup_notice")}</p> })}
            <Banner message=form.error/>
            <LoginFields
                form=form
                busy=busy
                on_submit=Callback::new(move |()| {
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    let client = client.get_value();
                    spawn_write(async move {
                        form.submit(&client).await;
                        busy.try_set(false);
                    });
                })
            />
        </div>
    }
}

#[component]
pub fn LoginFields(
    form: LoginForm,
    busy: RwSignal<bool>,
    on_submit: Callback<()>,
) -> impl IntoView {
    view! {
        <form
            class="eu-card"
            on:submit=move |event| {
                event.prevent_default();
                on_submit.run(());
            }
        >
            <TextField
                id="email"
                label=t("auth.email")
                value=form.email
                kind="email"
                autocomplete="username"
                required=true
                disabled=busy
            />
            <TextField
                id="password"
                label=t("auth.password")
                value=form.password
                kind="password"
                autocomplete="current-password"
                required=true
                disabled=busy
            />
            <Button submit=true loading=busy>{t("login.submit")}</Button>
        </form>
    }
}

const SETUP_FIELDS: [&str; 6] = [
    "email",
    "password",
    "first_name",
    "last_name",
    "store_name",
    "country_code",
];

#[derive(Clone, Copy, Default)]
pub struct SetupForm {
    pub first_name: RwSignal<String>,
    pub last_name: RwSignal<String>,
    pub email: RwSignal<String>,
    pub password: RwSignal<String>,
    pub confirmation: RwSignal<String>,
    pub store_name: RwSignal<String>,
    pub country_code: RwSignal<String>,
    pub error: RwSignal<Option<String>>,
    pub bad_token: RwSignal<bool>,
    pub fields: RwSignal<Fields>,
}

impl SetupForm {
    pub fn request(&self, token: &str) -> SetupRequest {
        let text = |signal: RwSignal<String>| signal.get_untracked().trim().to_owned();
        SetupRequest {
            setup_token: token.into(),
            email: text(self.email),
            password: self.password.get_untracked(),
            first_name: text(self.first_name),
            last_name: text(self.last_name),
            store_name: text(self.store_name),
            country_code: text(self.country_code),
        }
    }

    pub async fn submit(self, client: &AdminClient, token: &str) -> bool {
        self.error.set(None);
        self.fields.set(Fields::new());
        let request = self.request(token);
        let local = if request.password != self.confirmation.get_untracked() {
            Some(("confirmation", t("setup.password_mismatch")))
        } else if request.country_code.is_empty() {
            Some(("country_code", t("setup.choose_country")))
        } else {
            None
        };
        if let Some((field, message)) = local {
            self.fields
                .set(Fields::from([(field.into(), message.into())]));
            return false;
        }
        match client.setup(&request).await {
            Ok(()) => true,
            Err(err) => {
                if err.code() == "setup_unavailable" {
                    self.bad_token.try_set(true);
                } else {
                    self.fields.try_set(field_errors(&err));
                    self.error
                        .try_set(Some(write_error(&err, t("setup.error"), &SETUP_FIELDS)));
                }
                false
            }
        }
    }
}

/// The setup token from the raw query string.
pub fn setup_token(search: &str) -> Option<String> {
    search
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("token="))
        .filter(|token| !token.is_empty())
        .map(percent_decode)
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = raw
            .get(i + 1..i + 3)
            .filter(|hex| bytes[i] == b'%' && hex.bytes().all(|b| b.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn token_problem(missing: bool) -> impl IntoView {
    view! {
        <div class="eu-card" role="alert">
            <p>{t("setup.token_error")}</p>
            {missing.then(|| view! { <p class="muted">{t("setup.missing_token")}</p> })}
        </div>
    }
}

pub fn setup_page(ctx: RouteCtx) -> impl IntoView {
    let token = setup_token(&window().location().search().unwrap_or_default());
    let body = match token {
        None => token_problem(true).into_any(),
        Some(token) => {
            let client = ctx.client;
            let loader = client.clone();
            let countries = Load::new(move || {
                let client = loader.clone();
                async move { client.setup_countries().await }
            });
            let form = SetupForm::default();
            let shared = StoredValue::new((client, token));
            (move || {
                if form.bad_token.get() {
                    token_problem(false).into_any()
                } else {
                    countries
                        .view(None, move |countries: Vec<Country>| {
                            setup_fields(form, shared, countries)
                        })
                        .into_any()
                }
            })
            .into_any()
        }
    };
    view! {
        <div class="entry">
            <h1>{t("setup.heading")}</h1>
            {body}
        </div>
    }
}

fn setup_fields(
    form: SetupForm,
    shared: StoredValue<(AdminClient, String)>,
    countries: Vec<Country>,
) -> impl IntoView {
    let busy = RwSignal::new(false);
    let err = move |key: &'static str| error_for(form.fields, key);
    let countries = StoredValue::new(countries);
    let country_error = err("country_code");
    view! {
        <Banner message=form.error/>
        <form
            class="stack"
            on:submit=move |event| {
                event.prevent_default();
                if busy.get_untracked() {
                    return;
                }
                busy.set(true);
                let (client, token) = shared.get_value();
                spawn_write(async move {
                    form.submit(&client, &token).await;
                    busy.try_set(false);
                });
            }
        >
            <fieldset class="eu-card" disabled=move || busy.get()>
                <legend>{t("setup.owner")}</legend>
                <div class="pair">
                    <TextField id="first_name" label=t("setup.first_name") value=form.first_name autocomplete="given-name" required=true error=err("first_name")/>
                    <TextField id="last_name" label=t("setup.last_name") value=form.last_name autocomplete="family-name" required=true error=err("last_name")/>
                </div>
                <TextField id="email" label=t("auth.email") value=form.email kind="email" autocomplete="username" required=true error=err("email")/>
                <TextField id="password" label=t("auth.password") value=form.password kind="password" autocomplete="new-password" required=true error=err("password")/>
                <TextField id="confirmation" label=t("setup.confirmation") value=form.confirmation kind="password" autocomplete="new-password" required=true error=err("confirmation")/>
            </fieldset>
            <fieldset class="eu-card" disabled=move || busy.get()>
                <legend>{t("setup.store")}</legend>
                <TextField id="store_name" label=t("setup.store_name") value=form.store_name autocomplete="organization" required=true error=err("store_name")/>
                <Field id="country_code" label=t("setup.country") error=country_error>
                    <select
                        class="eu-input"
                        id="country_code"
                        required=true
                        aria-invalid=move || country_error.with(Option::is_some).then_some("true")
                        on:change=move |event| form.country_code.set(event_target_value(&event))
                    >
                        <option value="">{t("setup.choose_country")}</option>
                        {countries
                            .get_value()
                            .into_iter()
                            .map(|c| view! { <option value=c.code>{c.name}</option> })
                            .collect_view()}
                    </select>
                </Field>
                {move || {
                    let code = form.country_code.get();
                    countries
                        .with_value(|list| list.iter().find(|c| c.code == code).map(|c| c.currency.clone()))
                        .map(|currency| {
                            view! { <p class="eu-label">{t("setup.currency")} ": " {currency}</p> }
                        })
                }}
            </fieldset>
            <div class="actions">
                <Button submit=true loading=busy>{t("setup.submit")}</Button>
            </div>
        </form>
    }
}

pub fn store_picker(ctx: RouteCtx) -> impl IntoView {
    let stores = match ctx.client.state() {
        SessionState::SignedIn(info) => info.stores.clone(),
        _ => Vec::new(),
    };
    // The shell already opened the last or only store; this is the fallback list.
    view! {
        <div class="entry">
            <h1>{t("stores.heading")}</h1>
            {if stores.is_empty() {
                view! { <p class="eu-empty eu-card">{t("stores.none")}</p> }.into_any()
            } else {
                view! {
                    <ul class="eu-card store-list">
                        {stores
                            .into_iter()
                            .map(|store| {
                                view! {
                                    <li>
                                        <a href=store_href(&store.id, "")>{store.name}</a>
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                .into_any()
            }}
        </div>
    }
}
