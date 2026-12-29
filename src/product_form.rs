//! Form state for the product editor and the requests a save sends.

use std::collections::{BTreeMap, BTreeSet};

use ecom_dashboard_core::{ClientError, StoreClient};
use leptos::prelude::*;
use serde_json::{Map, Value, json};

use crate::api::{Call, Media, OptionType, Product, Variant, money, optional};
use crate::locale::t;
use crate::ui::{Fields, Rows, field_errors};

pub const MAX_UNCONFIRMED_COMBINATIONS: usize = 250;

/// One chosen value per option type, keyed by option type id.
pub type Picks = BTreeMap<String, String>;

#[derive(Clone)]
pub struct VariantForm {
    /// Stable identity for rows, including unsaved ones.
    pub key: usize,
    pub saved: RwSignal<Option<Variant>>,
    pub sku: RwSignal<String>,
    pub price: RwSignal<String>,
    pub stock: RwSignal<String>,
    pub picks: RwSignal<Picks>,
    pub errors: RwSignal<Fields>,
}

#[derive(Clone)]
pub struct MediaForm {
    pub media: Media,
    pub saved_alt: RwSignal<String>,
    pub alt: RwSignal<String>,
    pub errors: RwSignal<Fields>,
}

#[derive(Clone, Copy)]
pub struct ProductForm {
    pub saved: RwSignal<Option<Product>>,
    pub currency: StoredValue<String>,
    pub name: RwSignal<String>,
    pub slug: RwSignal<String>,
    pub description: RwSignal<String>,
    pub category_ids: RwSignal<Vec<String>>,
    pub option_types: StoredValue<Vec<OptionType>>,
    /// Option types this product offers, in the order staff added them.
    pub offered: RwSignal<Vec<String>>,
    pub variants: RwSignal<Vec<VariantForm>>,
    pub removed: StoredValue<Vec<String>>,
    pub media: RwSignal<Vec<MediaForm>>,
    pub errors: RwSignal<Fields>,
    next_key: StoredValue<usize>,
    rows: Rows,
}

pub fn picks_for(types: &[OptionType], values: &[String]) -> Picks {
    types
        .iter()
        .filter_map(|kind| {
            kind.values
                .iter()
                .find(|value| values.contains(&value.id))
                .map(|value| (kind.id.clone(), value.id.clone()))
        })
        .collect()
}

pub fn picks_text(types: &[OptionType], picks: &Picks) -> String {
    types
        .iter()
        .filter_map(|kind| {
            let id = picks.get(&kind.id)?;
            let value = kind.values.iter().find(|value| &value.id == id)?;
            Some(format!("{}: {}", kind.label, value.label))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A non-negative decimal such as `12` or `12.50`.
pub fn is_price(value: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match value.trim().split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(value.trim()),
    }
}

pub fn stock_count(value: &str) -> Option<i32> {
    match value.trim() {
        "" => Some(0),
        count => count.parse::<i32>().ok().filter(|count| *count >= 0),
    }
}

fn option_body(picks: &Picks) -> Value {
    picks
        .iter()
        .map(|(kind, value)| json!({ "option_type_id": kind, "option_value_id": value }))
        .collect()
}

/// True when the builder should ask before creating this many variants.
pub fn needs_confirmation(count: usize) -> bool {
    count > MAX_UNCONFIRMED_COMBINATIONS
}

pub fn combination_count(selection: &[(String, Vec<String>)]) -> usize {
    let mut chosen = selection
        .iter()
        .filter(|(_, values)| !values.is_empty())
        .peekable();
    if chosen.peek().is_none() {
        return 0;
    }
    chosen.fold(1usize, |total, (_, values)| {
        total.saturating_mul(values.len())
    })
}

pub fn combinations(selection: &[(String, Vec<String>)]) -> Vec<Picks> {
    if combination_count(selection) == 0 {
        return Vec::new();
    }
    selection
        .iter()
        .filter(|(_, values)| !values.is_empty())
        .fold(vec![Picks::new()], |rows, (kind, values)| {
            rows.iter()
                .flat_map(|row| {
                    values.iter().map(move |value| {
                        let mut row = row.clone();
                        row.insert(kind.clone(), value.clone());
                        row
                    })
                })
                .collect()
        })
}

impl VariantForm {
    fn new(key: usize, saved: Option<Variant>, types: &[OptionType]) -> Self {
        let base = saved.clone().unwrap_or_default();
        Self {
            key,
            sku: RwSignal::new(base.sku.clone().unwrap_or_default()),
            price: RwSignal::new(
                base.price
                    .as_ref()
                    .map(|p| p.amount.clone())
                    .unwrap_or_default(),
            ),
            stock: RwSignal::new(base.stock.to_string()),
            picks: RwSignal::new(picks_for(types, &base.option_value_ids)),
            saved: RwSignal::new(saved),
            errors: RwSignal::new(Fields::new()),
        }
    }

    fn accept(&self, variant: Variant, types: &[OptionType]) {
        self.sku.set(variant.sku.clone().unwrap_or_default());
        self.price.set(
            variant
                .price
                .as_ref()
                .map(|p| p.amount.clone())
                .unwrap_or_default(),
        );
        self.stock.set(variant.stock.to_string());
        self.picks.set(picks_for(types, &variant.option_value_ids));
        self.saved.set(Some(variant));
    }

    fn validate(&self) -> Fields {
        let mut errors = Fields::new();
        let price = self.price.get_untracked();
        if price.trim().is_empty() {
            if self
                .saved
                .with_untracked(|v| v.as_ref().is_some_and(|v| v.price.is_some()))
            {
                errors.insert("price".into(), t("product.price_kept").into());
            }
        } else if !is_price(&price) {
            errors.insert("price".into(), t("product.price_invalid").into());
        }
        if stock_count(&self.stock.get_untracked()).is_none() {
            errors.insert("stock".into(), t("product.stock_invalid").into());
        }
        errors
    }

    /// The create or patch this row needs, or `None` when it is unchanged.
    pub fn call(&self, product: &str, currency: &str, types: &[OptionType]) -> Option<Call> {
        let sku = self.sku.get_untracked().trim().to_owned();
        let price = self.price.get_untracked().trim().to_owned();
        let stock = stock_count(&self.stock.get_untracked()).unwrap_or(0);
        let picks = self.picks.get_untracked();
        let mut body = Map::new();
        match self.saved.get_untracked() {
            None => {
                if !sku.is_empty() {
                    body.insert("sku".into(), json!(sku));
                }
                if !price.is_empty() {
                    body.insert("price".into(), money(&price, currency));
                }
                body.insert("stock".into(), json!(stock));
                body.insert("options".into(), option_body(&picks));
                Some(Call::new(
                    "POST",
                    format!("/products/{product}/variants"),
                    Some(body.into()),
                ))
            }
            Some(saved) => {
                if sku != saved.sku.clone().unwrap_or_default() {
                    body.insert("sku".into(), json!(sku));
                }
                if !price.is_empty()
                    && saved.price.as_ref().map(|p| p.amount.as_str()) != Some(&price)
                {
                    body.insert("price".into(), money(&price, currency));
                }
                if stock != saved.stock {
                    body.insert("stock".into(), json!(stock));
                }
                if picks != picks_for(types, &saved.option_value_ids) {
                    body.insert("options".into(), option_body(&picks));
                }
                (!body.is_empty()).then(|| {
                    Call::new(
                        "PATCH",
                        format!("/products/{product}/variants/{}", saved.id),
                        Some(body.into()),
                    )
                })
            }
        }
    }
}

impl MediaForm {
    fn new(media: Media) -> Self {
        let alt = media.alt.clone().unwrap_or_default();
        Self {
            media,
            saved_alt: RwSignal::new(alt.clone()),
            alt: RwSignal::new(alt),
            errors: RwSignal::new(Fields::new()),
        }
    }
}

impl ProductForm {
    pub fn new(product: Option<Product>, currency: String, types: Vec<OptionType>) -> Self {
        let variants: Vec<VariantForm> = match &product {
            Some(product) => product
                .variants
                .iter()
                .enumerate()
                .map(|(key, variant)| VariantForm::new(key, Some(variant.clone()), &types))
                .collect(),
            None => vec![VariantForm::new(0, None, &types)],
        };
        let used: BTreeSet<String> = variants
            .iter()
            .flat_map(|row| row.picks.get_untracked().into_keys())
            .collect();
        let offered = types
            .iter()
            .filter(|k| used.contains(&k.id))
            .map(|k| k.id.clone())
            .collect();
        let text = |get: fn(&Product) -> String| {
            RwSignal::new(product.as_ref().map(get).unwrap_or_default())
        };
        Self {
            currency: StoredValue::new(currency),
            name: text(|p| p.name.clone()),
            slug: text(|p| p.slug.clone()),
            description: text(|p| p.description.clone().unwrap_or_default()),
            category_ids: RwSignal::new(
                product
                    .as_ref()
                    .map(|p| p.category_ids.clone())
                    .unwrap_or_default(),
            ),
            offered: RwSignal::new(offered),
            next_key: StoredValue::new(variants.len()),
            rows: Rows::here(),
            variants: RwSignal::new(variants),
            removed: StoredValue::new(Vec::new()),
            media: RwSignal::new(
                product
                    .as_ref()
                    .map(|p| p.media.iter().cloned().map(MediaForm::new).collect())
                    .unwrap_or_default(),
            ),
            option_types: StoredValue::new(types),
            errors: RwSignal::new(Fields::new()),
            saved: RwSignal::new(product),
        }
    }

    pub fn id(&self) -> Option<String> {
        self.saved
            .with_untracked(|p| p.as_ref().map(|p| p.id.clone()))
    }

    pub fn status(&self) -> String {
        self.saved.with(|p| {
            p.as_ref()
                .map_or_else(|| "draft".into(), |p| p.status.clone())
        })
    }

    /// Activation needs at least one variant with a base price.
    pub fn can_activate(&self) -> bool {
        self.variants.with(|rows| {
            rows.iter()
                .any(|row| row.price.with(|price| is_price(price)))
        })
    }

    pub fn add_variant(&self) -> VariantForm {
        let first = self.variants.with_untracked(|rows| rows.first().cloned());
        let key = self.next_key.get_value();
        self.next_key.set_value(key + 1);
        let row = self.rows.make(|| VariantForm::new(key, None, &[]));
        if let Some(first) = first {
            row.price.set(first.price.get_untracked());
            row.stock.set(first.stock.get_untracked());
        }
        self.variants.update(|rows| rows.push(row.clone()));
        row
    }

    pub fn remove_variant(&self, key: usize) {
        if self.variants.with_untracked(Vec::len) < 2 {
            return;
        }
        if let Some(saved) = self.variants.with_untracked(|rows| {
            rows.iter()
                .find(|row| row.key == key)
                .and_then(|row| row.saved.get_untracked())
        }) {
            self.removed.update_value(|removed| removed.push(saved.id));
        }
        self.variants
            .update(|rows| rows.retain(|row| row.key != key));
    }

    pub fn offer(&self, kind: &str, on: bool) {
        self.offered.update(|offered| {
            offered.retain(|id| id != kind);
            if on {
                offered.push(kind.into());
            }
        });
        if !on {
            for row in self.variants.get_untracked() {
                row.picks.update(|picks| {
                    picks.remove(kind);
                });
            }
        }
    }

    /// Adds a variant for every combination not already present. Variants without
    /// a full set of options take the first new combinations.
    pub fn generate(&self, selection: &[(String, Vec<String>)]) {
        let kinds: Vec<&String> = selection
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, _)| k)
            .collect();
        let mut rows = self.variants.get_untracked();
        let mut present: Vec<Picks> = rows.iter().map(|row| row.picks.get_untracked()).collect();
        let mut spare: Vec<VariantForm> = rows
            .drain(..)
            .filter(|row| {
                row.picks
                    .with_untracked(|p| kinds.iter().any(|kind| !p.contains_key(*kind)))
            })
            .collect();
        spare.reverse();
        for picks in combinations(selection) {
            if present.contains(&picks) {
                continue;
            }
            let row = spare.pop().unwrap_or_else(|| self.add_variant());
            row.picks.set(picks.clone());
            present.push(picks);
        }
    }

    fn validate(&self) -> bool {
        let mut ok = true;
        self.errors.set(Fields::new());
        if self.name.with_untracked(|name| name.trim().is_empty()) {
            self.errors.update(|e| {
                e.insert("name".into(), t("product.name_required").into());
            });
            ok = false;
        }
        for row in self.variants.get_untracked() {
            let errors = row.validate();
            ok &= errors.is_empty();
            row.errors.set(errors);
        }
        for media in self.media.get_untracked() {
            media.errors.set(Fields::new());
        }
        ok
    }

    fn create_call(&self, first: &VariantForm) -> Call {
        let price = first.price.get_untracked();
        Call::new(
            "POST",
            "/products",
            Some(json!({
                "name": self.name.get_untracked().trim(),
                "slug": optional(&self.slug.get_untracked()),
                "description": optional(&self.description.get_untracked()),
                "category_ids": self.category_ids.get_untracked(),
                "sku": optional(&first.sku.get_untracked()),
                "price": optional(&price).map(|price| money(price, &self.currency.get_value())),
                "stock": stock_count(&first.stock.get_untracked()).unwrap_or(0),
            })),
        )
    }

    pub fn product_patch(&self, saved: &Product) -> Option<Call> {
        let mut body = Map::new();
        let name = self.name.get_untracked().trim().to_owned();
        let slug = self.slug.get_untracked().trim().to_owned();
        let description = self.description.get_untracked();
        let categories = self.category_ids.get_untracked();
        if name != saved.name {
            body.insert("name".into(), json!(name));
        }
        if !slug.is_empty() && slug != saved.slug {
            body.insert("slug".into(), json!(slug));
        }
        if description != saved.description.clone().unwrap_or_default() {
            body.insert("description".into(), json!(description));
        }
        if categories != saved.category_ids {
            body.insert("category_ids".into(), json!(categories));
        }
        (!body.is_empty()).then(|| {
            Call::new(
                "PATCH",
                format!("/products/{}", saved.id),
                Some(body.into()),
            )
        })
    }

    fn accept_product(&self, product: Product) {
        self.name.set(product.name.clone());
        self.slug.set(product.slug.clone());
        self.description
            .set(product.description.clone().unwrap_or_default());
        self.category_ids.set(product.category_ids.clone());
        self.saved.set(Some(product));
    }

    /// Saves every pending change. Changes that landed stay recorded, so a retry
    /// after a failure sends only what is left.
    pub async fn save(&self, api: &StoreClient) -> Result<String, Option<ClientError>> {
        if !self.validate() {
            return Err(None);
        }
        let types = self.option_types.get_value();
        let currency = self.currency.get_value();
        let rows = self.variants.get_untracked();
        let bind = |target: RwSignal<Fields>| {
            move |err: ClientError| {
                target.try_set(field_errors(&err));
                Some(err)
            }
        };

        let alive = || {
            if self.saved.is_disposed() {
                Err(Some(ClientError::Network("page closed".into())))
            } else {
                Ok(())
            }
        };

        let id = match self.saved.get_untracked() {
            None => {
                let first = rows.first().ok_or(None)?;
                let created: Product = self.create_call(first).send(api).await.map_err(|err| {
                    let (variant, product): (Fields, Fields) =
                        field_errors(&err).into_iter().partition(|(field, _)| {
                            matches!(field.as_str(), "sku" | "price" | "stock")
                        });
                    first.errors.try_set(variant);
                    self.errors.try_set(product);
                    Some(err)
                })?;
                alive()?;
                let picks = first.picks.get_untracked();
                if let Some(variant) = created.variants.first() {
                    first.accept(variant.clone(), &types);
                    first.picks.set(picks);
                }
                let id = created.id.clone();
                self.accept_product(created);
                id
            }
            Some(saved) => {
                if let Some(call) = self.product_patch(&saved) {
                    let product = call.send(api).await.map_err(bind(self.errors))?;
                    alive()?;
                    self.accept_product(product);
                }
                saved.id
            }
        };

        for row in &rows {
            if let Some(call) = row.call(&id, &currency, &types) {
                let variant = call.send(api).await.map_err(bind(row.errors))?;
                alive()?;
                row.accept(variant, &types);
            }
        }
        while let Some(variant) = self.removed.with_value(|removed| removed.last().cloned()) {
            Call::new("DELETE", format!("/products/{id}/variants/{variant}"), None)
                .send::<Value>(api)
                .await?;
            alive()?;
            self.removed.update_value(|removed| {
                removed.pop();
            });
        }
        for media in self.media.get_untracked() {
            let alt = media.alt.get_untracked();
            if alt != media.saved_alt.get_untracked() {
                Call::new(
                    "PATCH",
                    format!("/products/{id}/media/{}", media.media.id),
                    Some(json!({ "alt": optional(&alt) })),
                )
                .send::<Value>(api)
                .await
                .map_err(bind(media.errors))?;
                media.saved_alt.try_set(alt);
            }
        }
        Ok(id)
    }

    pub async fn transition(
        &self,
        api: &StoreClient,
        action: &str,
    ) -> Result<(), Option<ClientError>> {
        let id = if action == "activate" {
            self.save(api).await?
        } else {
            self.id().ok_or(None)?
        };
        let product: Product =
            Call::new("POST", format!("/products/{id}/{action}"), Some(json!({})))
                .send(api)
                .await?;
        self.saved.try_update(|saved| {
            if let Some(saved) = saved {
                saved.status = product.status;
            }
        });
        Ok(())
    }

    pub async fn upload(
        &self,
        api: &StoreClient,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
        alt: &str,
    ) -> Result<(), ClientError> {
        #[derive(serde::Deserialize)]
        struct File {
            id: String,
        }
        let id = self
            .id()
            .ok_or_else(|| ClientError::Decode("product is not saved".into()))?;
        let file: File = api.upload(filename, content_type, bytes).await?;
        let alt = optional(alt)
            .map(str::to_owned)
            .or_else(|| self.name.try_get_untracked())
            .unwrap_or_default();
        let media: Media = Call::new(
            "POST",
            format!("/products/{id}/media"),
            Some(json!({ "file_id": file.id, "alt": alt })),
        )
        .send(api)
        .await?;
        if !self.media.is_disposed() {
            let media = self.rows.make(|| MediaForm::new(media));
            self.media.update(|rows| rows.push(media));
        }
        Ok(())
    }

    pub async fn remove_media(&self, api: &StoreClient, media: &str) -> Result<(), ClientError> {
        let Some(id) = self.id() else { return Ok(()) };
        Call::new("DELETE", format!("/products/{id}/media/{media}"), None)
            .send::<Value>(api)
            .await?;
        self.media
            .try_update(|rows| rows.retain(|row| row.media.id != media));
        Ok(())
    }
}
