//! Form state for the product editor and the requests a save sends.

use std::collections::{BTreeMap, BTreeSet};

use ecom_dashboard_core::{ClientError, StoreClient};
use leptos::prelude::*;
use serde_json::{Map, Value, json};

use crate::api::{Call, Media, OptionType, Product, Variant, money, optional};
use crate::locale::t;
use crate::ui::{Fields, Rows, field_errors, settle};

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
    pub tax_category: RwSignal<String>,
    pub delivery_profile: RwSignal<String>,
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

/// Field errors of a failed save, with price refusals in plain words.
fn save_errors(err: &ClientError) -> Fields {
    let mut fields = field_errors(err);
    // Product and variant routes report invalid_price as a validation_error on price.
    if err.code() == "invalid_price" || fields.contains_key("price") {
        fields.insert("price".into(), t("product.price_refused").into());
    }
    fields
}

/// Units left to sell when some stock on hand is reserved.
pub fn available(saved: RwSignal<Option<Variant>>) -> Option<i32> {
    saved.with(|v| {
        v.as_ref()
            .filter(|v| v.available_stock != v.stock)
            .map(|v| v.available_stock)
    })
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

    fn draft(&self) -> Draft {
        Draft {
            saved: self.saved.get_untracked(),
            sku: self.sku.get_untracked(),
            price: self.price.get_untracked(),
            stock: self.stock.get_untracked(),
            picks: self.picks.get_untracked(),
        }
    }

    fn settle(&self, sent: &Draft, variant: Variant, types: &[OptionType]) {
        settle(self.sku, &sent.sku, variant.sku.clone().unwrap_or_default());
        let price = variant
            .price
            .as_ref()
            .map(|p| p.amount.clone())
            .unwrap_or_default();
        settle(self.price, &sent.price, price);
        settle(self.stock, &sent.stock, variant.stock.to_string());
        settle(
            self.picks,
            &sent.picks,
            picks_for(types, &variant.option_value_ids),
        );
        self.saved.try_set(Some(variant));
    }
}

/// A variant row's values at the moment save was pressed.
struct Draft {
    saved: Option<Variant>,
    sku: String,
    price: String,
    stock: String,
    picks: Picks,
}

impl Draft {
    /// The create or patch this row needs, or `None` when it is unchanged.
    fn call(&self, product: &str, currency: &str, types: &[OptionType]) -> Option<Call> {
        let sku = self.sku.trim();
        let price = self.price.trim();
        let stock = stock_count(&self.stock).unwrap_or(0);
        let mut body = Map::new();
        match &self.saved {
            None => {
                if !sku.is_empty() {
                    body.insert("sku".into(), json!(sku));
                }
                if !price.is_empty() {
                    body.insert("price".into(), money(price, currency));
                }
                body.insert("stock".into(), json!(stock));
                body.insert("options".into(), option_body(&self.picks));
                Some(Call::new(
                    "POST",
                    format!("/products/{product}/variants"),
                    Some(body.into()),
                ))
            }
            Some(saved) => {
                if sku != saved.sku.as_deref().unwrap_or_default() {
                    body.insert("sku".into(), json!(sku));
                }
                if !price.is_empty()
                    && saved.price.as_ref().map(|p| p.amount.as_str()) != Some(price)
                {
                    body.insert("price".into(), money(price, currency));
                }
                if stock != saved.stock {
                    body.insert("stock".into(), json!(stock));
                }
                if self.picks != picks_for(types, &saved.option_value_ids) {
                    body.insert("options".into(), option_body(&self.picks));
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
            tax_category: text(|p| p.tax_category_id.clone().unwrap_or_default()),
            delivery_profile: text(|p| p.delivery_profile_id.clone().unwrap_or_default()),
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

    /// Adds a variant for every combination not already present. A variant that already
    /// agrees with a combination takes on its missing values; no existing value changes.
    pub fn generate(&self, selection: &[(String, Vec<String>)]) {
        let rows = self.variants.get_untracked();
        let mut present: Vec<Picks> = rows.iter().map(|row| row.picks.get_untracked()).collect();
        let mut free: Vec<usize> = (0..rows.len()).collect();
        for picks in combinations(selection) {
            let holds = |have: &Picks| picks.iter().all(|(k, v)| have.get(k) == Some(v));
            if present.iter().any(holds) {
                continue;
            }
            let reuse = free
                .iter()
                .enumerate()
                .filter(|(_, i)| {
                    picks
                        .iter()
                        .all(|(k, v)| present[**i].get(k).is_none_or(|have| have == v))
                })
                .max_by_key(|(_, i)| {
                    (
                        present[**i]
                            .keys()
                            .filter(|k| picks.contains_key(*k))
                            .count(),
                        std::cmp::Reverse(**i),
                    )
                })
                .map(|(slot, i)| (slot, *i));
            match reuse {
                Some((slot, i)) => {
                    free.remove(slot);
                    let mut merged = present[i].clone();
                    merged.extend(picks);
                    rows[i].picks.set(merged.clone());
                    present[i] = merged;
                }
                None => {
                    self.add_variant().picks.set(picks.clone());
                    present.push(picks);
                }
            }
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
        if self.id().is_some() && self.slug.with_untracked(|slug| slug.trim().is_empty()) {
            self.errors.update(|e| {
                e.insert("slug".into(), t("product.slug_required").into());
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
        let mut body = json!({
            "name": self.name.get_untracked().trim(),
            "slug": optional(&self.slug.get_untracked()),
            "description": optional(&self.description.get_untracked()),
            "category_ids": self.category_ids.get_untracked(),
            "sku": optional(&first.sku.get_untracked()),
            "price": optional(&price).map(|price| money(price, &self.currency.get_value())),
            "stock": stock_count(&first.stock.get_untracked()).unwrap_or(0),
        });
        if let Some(category) = optional(&self.tax_category.get_untracked()) {
            body["tax_category_id"] = json!(category);
        }
        if let Some(profile) = optional(&self.delivery_profile.get_untracked()) {
            body["delivery_profile_id"] = json!(profile);
        }
        Call::new("POST", "/products", Some(body))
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
        let tax = self.tax_category.get_untracked();
        if optional(&tax) != saved.tax_category_id.as_deref() {
            body.insert("tax_category_id".into(), json!(optional(&tax)));
        }
        let profile = self.delivery_profile.get_untracked();
        if optional(&profile) != saved.delivery_profile_id.as_deref() {
            body.insert("delivery_profile_id".into(), json!(optional(&profile)));
        }
        (!body.is_empty()).then(|| {
            Call::new(
                "PATCH",
                format!("/products/{}", saved.id),
                Some(body.into()),
            )
        })
    }

    /// Saves every pending change. Changes that landed stay recorded, so a retry
    /// after a failure sends only what is left. Once started, the save finishes
    /// even when the page is closed.
    pub async fn save(&self, api: &StoreClient) -> Result<String, Option<ClientError>> {
        if !self.validate() {
            return Err(None);
        }
        let types = self.option_types.get_value();
        let currency = self.currency.get_value();
        let mut rows: Vec<(VariantForm, Draft)> = self
            .variants
            .get_untracked()
            .into_iter()
            .map(|row| {
                let draft = row.draft();
                (row, draft)
            })
            .collect();
        let removed = self.removed.get_value();
        let media: Vec<(MediaForm, String)> = self
            .media
            .get_untracked()
            .into_iter()
            .filter_map(|media| {
                let alt = media.alt.get_untracked();
                (alt != media.saved_alt.get_untracked()).then_some((media, alt))
            })
            .collect();
        let fields = [
            self.name,
            self.slug,
            self.description,
            self.tax_category,
            self.delivery_profile,
        ];
        let sent = fields.map(|field| field.get_untracked());
        let categories = self.category_ids.get_untracked();
        let accept = |product: Product| {
            let saved = [
                product.name.clone(),
                product.slug.clone(),
                product.description.clone().unwrap_or_default(),
                product.tax_category_id.clone().unwrap_or_default(),
                product.delivery_profile_id.clone().unwrap_or_default(),
            ];
            for ((field, sent), saved) in fields.into_iter().zip(&sent).zip(saved) {
                settle(field, sent, saved);
            }
            settle(self.category_ids, &categories, product.category_ids.clone());
            self.saved.try_set(Some(product));
        };
        let bind = |target: RwSignal<Fields>| {
            move |err: ClientError| {
                target.try_set(save_errors(&err));
                Some(err)
            }
        };

        let id = match self.saved.get_untracked() {
            None => {
                let (first, draft) = rows.first_mut().ok_or(None)?;
                let created: Product = self.create_call(first).send(api).await.map_err(|err| {
                    let (variant, product): (Fields, Fields) =
                        save_errors(&err).into_iter().partition(|(field, _)| {
                            matches!(field.as_str(), "sku" | "price" | "stock")
                        });
                    first.errors.try_set(variant);
                    self.errors.try_set(product);
                    Some(err)
                })?;
                draft.saved = created.variants.first().cloned();
                if let Some(variant) = draft.saved.clone() {
                    first.settle(draft, variant, &types);
                    // The options are still pending, so keep them on screen.
                    settle(first.picks, &Picks::new(), draft.picks.clone());
                }
                let id = created.id.clone();
                accept(created);
                id
            }
            Some(saved) => {
                if let Some(call) = self.product_patch(&saved) {
                    accept(call.send(api).await.map_err(bind(self.errors))?);
                }
                saved.id
            }
        };

        let saved_rows = rows.iter().filter(|(_, d)| d.saved.is_some()).count();
        let mut pending: Vec<_> = rows
            .into_iter()
            .filter_map(|(row, draft)| Some((draft.call(&id, &currency, &types)?, row, draft)))
            .collect();
        let mut removed = removed;
        // Free removed SKUs before reusing them, but the kernel keeps the last variant.
        let kept = if saved_rows == 0 { removed.pop() } else { None };
        for variant in removed {
            self.delete_variant(api, &id, variant).await?;
        }
        if let Some(kept) = kept {
            // Create one replacement, then drop the held variant before the others.
            let at = pending
                .iter()
                .position(|(c, _, _)| c.method == "POST")
                .ok_or(None)?;
            let (call, row, draft) = pending.remove(at);
            let wanted = draft.sku.trim();
            if !wanted.is_empty() {
                Call::new(
                    "PATCH",
                    format!("/products/{id}/variants/{}", kept),
                    Some(json!({ "sku": "" })),
                )
                .send::<Value>(api)
                .await?;
            }
            let variant = call.send(api).await.map_err(bind(row.errors))?;
            row.settle(&draft, variant, &types);
            self.delete_variant(api, &id, kept).await?;
        }
        for (call, row, draft) in pending {
            let variant = call.send(api).await.map_err(bind(row.errors))?;
            row.settle(&draft, variant, &types);
        }
        for (media, alt) in media {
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
        Ok(id)
    }

    async fn delete_variant(
        &self,
        api: &StoreClient,
        product: &str,
        variant: String,
    ) -> Result<(), Option<ClientError>> {
        Call::new(
            "DELETE",
            format!("/products/{product}/variants/{variant}"),
            None,
        )
        .send::<Value>(api)
        .await?;
        self.removed
            .try_update_value(|removed| removed.retain(|id| id != &variant));
        Ok(())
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
        let target = self.upload_target(alt)?;
        self.attach(api, target, filename, content_type, bytes)
            .await
    }

    /// The product and alt text for an upload, read before the file loads.
    pub fn upload_target(&self, alt: &str) -> Result<(String, String), ClientError> {
        let id = self
            .id()
            .ok_or_else(|| ClientError::Decode("product is not saved".into()))?;
        let alt = optional(alt)
            .map(str::to_owned)
            .unwrap_or_else(|| self.name.get_untracked());
        Ok((id, alt))
    }

    pub async fn attach(
        &self,
        api: &StoreClient,
        (id, alt): (String, String),
        filename: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Result<(), ClientError> {
        #[derive(serde::Deserialize)]
        struct File {
            id: String,
        }
        let file: File = api.upload(filename, content_type, bytes).await?;
        let media: Media = Call::new(
            "POST",
            format!("/products/{id}/media"),
            Some(json!({ "file_id": file.id, "alt": optional(&alt) })),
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
