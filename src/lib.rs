pub mod api;
pub mod auth;
pub mod locale;
pub mod ui;

use ecom_dashboard_core::{Dashboard, DashboardBuilder, Route};

pub fn dashboard() -> DashboardBuilder {
    Dashboard::builder()
        .page(Route::Setup, auth::setup_page)
        .page(Route::Login, auth::login_page)
        .page(Route::StorePicker, auth::store_picker)
}

pub fn mount() {
    dashboard().mount();
}
