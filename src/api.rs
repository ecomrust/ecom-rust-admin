use ecom_dashboard_core::{ClientError, StoreClient};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Context {
    pub default_currency: String,
    pub timezone: String,
}

pub async fn context(api: &StoreClient) -> Result<Context, ClientError> {
    api.get("/dashboard_context").await
}
