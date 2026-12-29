mod common;

use common::{auth, client, signed_in};
use ecom_dashboard_core::store_href;
use ecom_rust_admin::api::context;
use ecom_rust_admin::auth::{LoginFields, LoginForm, SetupForm, setup_token};
use ecom_rust_admin::locale::t;
use futures_executor::block_on;
use leptos::prelude::*;
use serde_json::json;

#[test]
fn login_form_renders_labelled_fields() {
    let html = Owner::new().with(|| {
        let form = LoginForm::default();
        let busy = RwSignal::new(false);
        view! { <LoginFields form=form busy=busy on_submit=Callback::new(|()| ())/> }.to_html()
    });
    assert!(
        html.contains(r#"<label for="email">Email</label>"#),
        "{html}"
    );
    assert!(
        html.contains(r#"<label for="password">Password</label>"#),
        "{html}"
    );
    assert!(html.contains(r#"type="password""#));
    assert!(html.contains("Sign in"));
}

#[test]
fn sign_in_sends_credentials_and_reports_rejection() {
    Owner::new().with(|| {
        let (fake, client) = client();
        let form = LoginForm::default();
        form.email.set(" a@example.com ".into());
        form.password.set("wrong".into());
        fake.reply(
            "POST /auth/login",
            401,
            json!({ "error": { "code": "invalid_credentials", "message": "Invalid credentials" } }),
        );
        assert!(!block_on(form.submit(&client)));
        assert_eq!(
            fake.bodies("POST /auth/login")[0],
            json!({ "email": "a@example.com", "password": "wrong" })
        );
        assert_eq!(
            form.error.get_untracked().as_deref(),
            Some("Email or password is incorrect. Try again.")
        );

        form.password.set("correct-horse".into());
        fake.reply("POST /auth/login", 200, auth());
        assert!(block_on(form.submit(&client)));
        assert!(client.is_signed_in());
        assert_eq!(form.password.get_untracked(), "");
    });
}

fn filled_setup() -> SetupForm {
    let form = SetupForm::default();
    form.first_name.set("A".into());
    form.last_name.set("B".into());
    form.email.set("a@example.com".into());
    form.password.set("correct-horse".into());
    form.confirmation.set("correct-horse".into());
    form.store_name.set("Shop".into());
    form.country_code.set("US".into());
    form
}

#[test]
fn setup_reads_its_token_and_maps_errors() {
    assert_eq!(setup_token("?token=abc%2Bd"), Some("abc+d".into()));
    assert_eq!(setup_token("?token="), None);
    assert_eq!(setup_token(""), None);
    assert_eq!(t("setup.submit"), "Create store");

    Owner::new().with(|| {
        let (fake, client) = client();
        let form = filled_setup();
        form.confirmation.set("other".into());
        assert!(!block_on(form.submit(&client, "tok")));
        assert!(form.fields.get_untracked().contains_key("confirmation"));
        assert!(fake.calls.borrow().is_empty());

        form.confirmation.set("correct-horse".into());
        fake.reply(
            "POST /auth/setup",
            422,
            json!({ "error": { "code": "validation_error", "message": "invalid",
                "fields": { "password": ["password must be 10 to 128 characters"] } } }),
        );
        assert!(!block_on(form.submit(&client, "tok")));
        assert_eq!(
            form.fields.get_untracked()["password"],
            "password must be 10 to 128 characters"
        );
        let sent = &fake.bodies("POST /auth/setup")[0];
        assert_eq!(sent["setup_token"], "tok");
        assert_eq!(sent["country_code"], "US");
        assert_eq!(sent["store_name"], "Shop");

        fake.reply(
            "POST /auth/setup",
            404,
            json!({ "error": { "code": "setup_unavailable", "message": "Setup is unavailable" } }),
        );
        assert!(!block_on(form.submit(&client, "tok")));
        assert!(form.bad_token.get_untracked());
    });
}

#[test]
fn store_currency_comes_from_dashboard_context() {
    let (fake, client) = signed_in();
    fake.reply(
        "GET /dashboard_context",
        200,
        json!({ "default_currency": "EUR", "timezone": "Europe/Paris", "name": "Shop" }),
    );
    let store = client.store("s2");
    let context = block_on(context(&store)).unwrap();
    assert_eq!(context.default_currency, "EUR");
    assert_eq!(fake.calls.borrow()[0].header("X-Ecom-Store-Id"), Some("s2"));
    assert_eq!(store_href("s2", ""), "/admin/s2");
}
