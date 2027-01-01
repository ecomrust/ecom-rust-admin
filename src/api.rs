use ecom_dashboard_core::{ClientError, StoreClient, new_idempotency_key};
use leptos::prelude::*;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct List<T> {
    pub data: Vec<T>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Context {
    pub default_currency: String,
    pub timezone: String,
}

pub async fn context(api: &StoreClient) -> Result<Context, ClientError> {
    api.get("/dashboard_context").await
}

pub async fn list<T: DeserializeOwned>(
    api: &StoreClient,
    path: &str,
) -> Result<Vec<T>, ClientError> {
    Ok(api.get::<List<T>>(path).await?.data)
}

/// One page of a cursor-paged list.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Page<T> {
    pub data: Vec<T>,
    #[serde(default)]
    pub meta: Meta,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Meta {
    pub next_cursor: Option<String>,
}

/// The path of one 25-row page, leaving out blank parameters.
pub fn page_path(path: &str, params: &[(&str, &str)], cursor: Option<&str>) -> String {
    let mut out = format!("{path}?limit=25");
    for (key, value) in params.iter().copied().chain(cursor.map(|c| ("cursor", c))) {
        let value = value.trim();
        if !value.is_empty() {
            out.push_str(&format!("&{key}={}", encode(value)));
        }
    }
    out
}

/// One write to the Admin API.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: &'static str,
    pub path: String,
    pub body: Option<Value>,
}

impl Call {
    pub fn new(method: &'static str, path: impl Into<String>, body: Option<Value>) -> Self {
        Self {
            method,
            path: path.into(),
            body,
        }
    }

    pub async fn send<T: DeserializeOwned>(&self, api: &StoreClient) -> Result<T, ClientError> {
        api.request(self.method, &self.path, self.body.clone())
            .await
    }
}

/// Whether a failed write may still have been applied.
pub fn unsettled(err: &ClientError) -> bool {
    match err {
        ClientError::Network(_) | ClientError::Decode(_) => true,
        ClientError::Api { status, code, .. } => match code.as_str() {
            "provider_unavailable" | "plugin_unavailable" => false,
            "idempotency_key_in_progress" | "idempotency_outcome_unknown" => true,
            _ => *status >= 500,
        },
    }
}

/// Whether the payment handler itself refused a write.
pub fn refused(err: &ClientError) -> bool {
    let ClientError::Api { code, fields, .. } = err else {
        return false;
    };
    match code.as_str() {
        // Session refresh can also answer validation_error, but never for these fields.
        "validation_error" => fields.contains_key("amount") || fields.contains_key("tax_amount"),
        "capture_exceeds_amount_owed"
        | "capture_exceeds_payment_amount"
        | "capture_in_flight"
        | "concurrent_update"
        | "currency_mismatch"
        | "not_found"
        | "partial_capture_unsupported"
        | "payment_failed"
        | "payment_in_progress"
        | "payment_not_capturable"
        | "payment_not_refundable"
        | "payment_not_voidable"
        | "provider_outcome_unknown"
        | "provider_unavailable"
        | "refund_amount_exceeds_balance" => true,
        _ => false,
    }
}

/// Payment writes whose outcome is unknown, each held with the key that sent it.
#[derive(Clone, Copy)]
pub struct Retries(StoredValue<Vec<(Call, String)>>);

impl Retries {
    pub fn new() -> Self {
        Self(StoredValue::new(Vec::new()))
    }

    pub fn held(self) -> Vec<Call> {
        self.0
            .with_value(|held| held.iter().map(|(c, _)| c.clone()).collect())
    }

    pub fn holds(self, call: &Call) -> bool {
        self.0
            .with_value(|held| held.iter().any(|(c, _)| c == call))
    }

    /// Sends `call`, reusing the key of an identical write whose outcome is unknown.
    pub async fn send<T: DeserializeOwned>(
        self,
        api: &StoreClient,
        call: Call,
    ) -> Result<T, ClientError> {
        let held = self.0.with_value(|held| {
            held.iter()
                .find(|(c, _)| *c == call)
                .map(|(_, k)| k.clone())
        });
        let retried = held.is_some();
        let key = held.unwrap_or_else(new_idempotency_key);
        let result = api
            .request_with_key::<T>(call.method, &call.path, call.body.clone(), &key)
            .await;
        let keep = match &result {
            Ok(_) => false,
            // Only a refusal from the payment handler settles a held write. Session,
            // access, and other failures can happen before the server reads the key.
            Err(err) if retried => !refused(err),
            Err(err) => unsettled(err),
        };
        self.0.try_update_value(|held| {
            held.retain(|(c, _)| *c != call);
            if keep {
                held.push((call, key));
            }
        });
        result
    }
}

impl Default for Retries {
    fn default() -> Self {
        Self::new()
    }
}

/// Percent-encodes a query value.
pub fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Money {
    pub amount: String,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Product {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub description: Option<String>,
    pub status: String,
    pub category_ids: Vec<String>,
    #[serde(default)]
    pub tax_category_id: Option<String>,
    #[serde(default)]
    pub delivery_profile_id: Option<String>,
    pub price: Option<Money>,
    pub updated_at: String,
    #[serde(default)]
    pub media: Vec<Media>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Variant {
    pub id: String,
    pub sku: Option<String>,
    pub price: Option<Money>,
    pub stock: i32,
    pub available_stock: i32,
    pub option_value_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Media {
    pub id: String,
    pub alt: Option<String>,
    pub original_url: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionType {
    pub id: String,
    pub label: String,
    pub values: Vec<OptionValue>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionValue {
    pub id: String,
    pub label: String,
}

pub fn products_path(search: &str) -> String {
    let search = search.trim();
    if search.is_empty() {
        "/products".into()
    } else {
        format!("/products?filter[search][contains]={}", encode(search))
    }
}

pub async fn products(api: &StoreClient, search: &str) -> Result<Vec<Product>, ClientError> {
    list(api, &products_path(search)).await
}

pub fn money(amount: &str, currency: &str) -> Value {
    serde_json::json!({ "amount": amount.trim(), "currency": currency })
}

/// Blank strings become null.
pub fn optional(value: &str) -> Option<&str> {
    Some(value.trim()).filter(|value| !value.is_empty())
}
