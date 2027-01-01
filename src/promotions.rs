//! The promotion list and editor.

use ecom_dashboard_core::{ClientError, Permissions, RouteCtx, StoreClient, store_href};
use ecom_ui::{Button, ButtonVariant, ConfirmDialog, MoneyText, Table, TextField};
use leptos::prelude::*;
use leptos_router::hooks::use_query_map;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::api::{self, Call, Context, Page, encode, optional, page_path};
use crate::inventory::{SEARCH, invalid, list_action, saved, whole};
use crate::locale::{items, t};
use crate::orders::is_zero;
use crate::product_form::is_price;
use crate::products::{load_with, tenant};
use crate::transfers::take_flag;
use crate::ui::{
    Badge, Banner, Card, Choices, Copyable, EmptyState, Field, Fields, Header, LinkButton, Pager,
    date, error_for, field_errors, known_error, spawn_write,
};

const AUTOMATIC: &str = "automatic";
const COUPON: &str = "coupon_code";
const PERCENT: &str = "flat_percent_item_total";
const FIXED: &str = "flat_rate";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Promotion {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub kind: String,
    pub code: Option<String>,
    pub state: String,
    pub starts_at: String,
    pub expires_at: Option<String>,
    pub usage_limit: Option<i32>,
    pub usage_count: i64,
    #[serde(default)]
    pub match_policy: String,
    pub can_be_deleted: bool,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Rule {
    pub kind: String,
    pub config: Value,
    #[serde(default)]
    pub product_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Action {
    pub kind: String,
    pub calculator: Option<Calculator>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Calculator {
    pub kind: String,
    pub config: Value,
}

impl Rule {
    fn input(&self) -> Value {
        json!({ "kind": self.kind, "config": self.config, "product_ids": self.product_ids })
    }
}

impl Action {
    fn input(&self) -> Value {
        let calculator = self
            .calculator
            .as_ref()
            .map(|c| json!({ "kind": c.kind, "config": c.config }));
        json!({ "kind": self.kind, "calculator": calculator })
    }

    fn order_discount(&self) -> Option<&Calculator> {
        self.calculator
            .as_ref()
            .filter(|c| self.kind == "order_discount" && matches!(c.kind.as_str(), PERCENT | FIXED))
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl Promotion {
    pub fn can_edit(permissions: &Permissions) -> bool {
        permissions.can("write_promotions")
    }

    pub fn can_delete(&self, permissions: &Permissions) -> bool {
        self.can_be_deleted && Self::can_edit(permissions)
    }

    fn trigger(&self) -> String {
        match self.kind.as_str() {
            AUTOMATIC => t("promotion.automatic").into(),
            COUPON => t("promotion.coupon").into(),
            other => other.into(),
        }
    }

    pub fn usage(&self) -> String {
        match self.usage_limit {
            Some(limit) => format!("{} / {limit}", self.usage_count),
            None => self.usage_count.to_string(),
        }
    }

    fn minimum(&self) -> Option<&Rule> {
        self.rules.iter().find(|r| r.kind == "item_total")
    }

    fn discount(&self) -> Option<(usize, &Calculator)> {
        self.actions
            .iter()
            .enumerate()
            .find_map(|(i, a)| Some((i, a.order_discount()?)))
    }

    fn other_actions(&self) -> bool {
        self.actions.len() > usize::from(self.discount().is_some())
    }

    /// Whether the promotion has rules or actions the form does not show.
    pub fn has_hidden(&self) -> bool {
        self.other_actions()
            || self.match_policy == "any"
            || self.rules.iter().any(|r| {
                r.kind != "item_total"
                    || r.config.get("amount_max").is_some()
                    || r.config["operator_min"] == "gt"
            })
    }

    fn discount_input(&self) -> (&'static str, String) {
        match self.discount() {
            Some((_, c)) if c.kind == FIXED => (FIXED, text(&c.config["amount"]["amount"])),
            Some((_, c)) => (PERCENT, text(&c.config["percent"])),
            None => (PERCENT, String::new()),
        }
    }

    fn minimum_input(&self) -> String {
        self.minimum()
            .map(|r| text(&r.config["amount_min"]))
            .unwrap_or_default()
    }

    fn rule_currency(&self) -> Option<String> {
        self.rules
            .iter()
            .find(|r| r.kind == "currency")
            .map(|r| text(&r.config["currency"]))
    }
}

pub fn promotions_path(search: &str, cursor: Option<&str>) -> String {
    page_path("/promotions", &[(SEARCH, search)], cursor)
}

fn promotion_path(id: &str) -> String {
    format!("/promotions/{}", encode(id))
}

pub fn promotion_error(err: &ClientError, banner: &str, shown: &[&str]) -> String {
    let known = [
        ("code_taken", t("error.code_taken")),
        ("promotion_already_used", t("error.promotion_already_used")),
    ];
    known_error(err, &known, banner, shown)
}

/// A percentage above 0 and at most 100 with up to four decimals.
pub fn is_percent(value: &str) -> bool {
    let value = value.trim();
    if !is_price(value) || is_zero(value) {
        return false;
    }
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    let whole = whole.trim_start_matches('0');
    fraction.len() <= 4
        && match whole.len() {
            0..=2 => true,
            3 => whole == "100" && is_zero(fraction),
            _ => false,
        }
}

// Wall-clock times in the store's time zone, as minutes since the Unix epoch.

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Minutes since the epoch of `YYYY-MM-DDTHH:MM`, ignoring anything after the minutes.
fn minutes(value: &str) -> Option<i64> {
    let head = value.get(..16)?.as_bytes();
    if head[4] != b'-' || head[7] != b'-' || head[10] != b'T' || head[13] != b':' {
        return None;
    }
    let part = |from: usize, to: usize| {
        let digits = &head[from..to];
        digits.iter().all(u8::is_ascii_digit).then(|| {
            digits
                .iter()
                .fold(0i64, |n, d| n * 10 + i64::from(d - b'0'))
        })
    };
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let (hour, minute) = (part(11, 13)?, part(14, 16)?);
    if year < 1 || !(1..=12).contains(&month) || hour > 23 || minute > 59 {
        return None;
    }
    let days = days_from_civil(year, month, day);
    (civil_from_days(days) == (year, month, day)).then_some(days * 1440 + hour * 60 + minute)
}

fn wall(minutes: i64) -> String {
    let (year, month, day) = civil_from_days(minutes.div_euclid(1440));
    let rest = minutes.rem_euclid(1440);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}",
        rest / 60,
        rest % 60
    )
}

/// Minutes the time zone is ahead of UTC at `utc`.
fn offset(utc: i64, timezone: &str) -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        use leptos::wasm_bindgen::JsCast;
        use web_sys::js_sys::{Array, Date, Function, Object, Reflect, global};
        let local = || {
            let options = Object::new();
            for (key, setting) in [
                ("timeZone", timezone),
                ("hourCycle", "h23"),
                ("year", "numeric"),
                ("month", "numeric"),
                ("day", "numeric"),
                ("hour", "numeric"),
                ("minute", "numeric"),
            ] {
                Reflect::set(&options, &key.into(), &setting.into()).ok()?;
            }
            let intl = Reflect::get(&global(), &"Intl".into()).ok()?;
            let constructor: Function = Reflect::get(&intl, &"DateTimeFormat".into())
                .ok()?
                .dyn_into()
                .ok()?;
            let formatter =
                Reflect::construct(&constructor, &Array::of2(&"en-US".into(), &options)).ok()?;
            let render: Function = Reflect::get(&formatter, &"formatToParts".into())
                .ok()?
                .dyn_into()
                .ok()?;
            let at = Date::new(&((utc * 60_000) as f64).into());
            let parts: Array = render.call1(&formatter, &at).ok()?.dyn_into().ok()?;
            let mut found = [0i64; 5];
            for part in parts.iter() {
                let kind = Reflect::get(&part, &"type".into()).ok()?.as_string()?;
                let slot = ["year", "month", "day", "hour", "minute"]
                    .iter()
                    .position(|k| *k == kind);
                if let Some(slot) = slot {
                    found[slot] = Reflect::get(&part, &"value".into())
                        .ok()?
                        .as_string()?
                        .parse()
                        .ok()?;
                }
            }
            let [year, month, day, hour, minute] = found;
            Some(days_from_civil(year, month, day) * 1440 + hour * 60 + minute)
        };
        local().map_or(0, |local| local - utc)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (utc, timezone);
        0
    }
}

/// A UTC timestamp as a `datetime-local` value in `timezone`.
pub fn to_local(timestamp: &str, timezone: &str) -> String {
    minutes(timestamp)
        .map(|utc| wall(utc + offset(utc, timezone)))
        .unwrap_or_default()
}

/// A `datetime-local` value in `timezone` as an RFC 3339 UTC timestamp.
pub fn to_utc(local: &str, timezone: &str) -> Option<String> {
    let local = minutes(local.trim())?;
    let guess = local - offset(local, timezone);
    let utc = local - offset(guess, timezone);
    Some(format!("{}:00Z", wall(utc)))
}

#[derive(Clone, Copy)]
pub struct PromotionForm {
    pub name: RwSignal<String>,
    pub description: RwSignal<String>,
    pub kind: RwSignal<String>,
    pub code: RwSignal<String>,
    pub discount: RwSignal<String>,
    pub value: RwSignal<String>,
    pub minimum: RwSignal<String>,
    pub starts: RwSignal<String>,
    pub ends: RwSignal<String>,
    pub limit: RwSignal<String>,
    pub errors: RwSignal<Fields>,
    pub error: RwSignal<Option<String>>,
    context: StoredValue<Context>,
    saved: StoredValue<Option<Promotion>>,
}

const SHOWN: [&str; 9] = [
    "name",
    "description",
    "kind",
    "code",
    "actions",
    "rules",
    "starts_at",
    "expires_at",
    "usage_limit",
];

/// Native inputs that report a partial value as blank.
const PARTIAL: [(&str, &str, &str); 3] = [
    ("starts_at", "promotion-starts", "promotion.date_invalid"),
    ("expires_at", "promotion-ends", "promotion.date_invalid"),
    ("usage_limit", "promotion-limit", "promotion.limit_invalid"),
];

/// Whether the input `id` holds a value the browser could not read.
fn bad_input(id: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        use web_sys::js_sys::Reflect;
        let read = || {
            let input = document().get_element_by_id(id)?;
            let validity = Reflect::get(&input, &"validity".into()).ok()?;
            Reflect::get(&validity, &"badInput".into()).ok()?.as_bool()
        };
        read().unwrap_or(false)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = id;
        false
    }
}

/// A date or number input that leaves a partial value in place, so submit can still see it.
#[component]
fn PartialField(
    id: &'static str,
    label: &'static str,
    kind: &'static str,
    value: RwSignal<String>,
    disabled: RwSignal<bool>,
    error: Signal<Option<String>>,
) -> impl IntoView {
    let input = NodeRef::<leptos::html::Input>::new();
    Effect::new(move |_| {
        let next = value.get();
        if let Some(input) = input.get()
            && input.value() != next
        {
            input.set_value(&next);
        }
    });
    view! {
        <Field id=id label=label error=error>
            <input
                class="eu-input"
                id=id
                type=kind
                node_ref=input
                disabled=move || disabled.get()
                aria-invalid=move || error.with(Option::is_some).then_some("true")
                aria-describedby=move || error.with(Option::is_some).then(|| format!("{id}-error"))
                on:input=move |event| value.set(event_target_value(&event))
            />
        </Field>
    }
}

impl PromotionForm {
    pub fn new(promotion: Option<&Promotion>, context: Context) -> Self {
        let blank = || RwSignal::new(String::new());
        let form = Self {
            name: blank(),
            description: blank(),
            kind: RwSignal::new(COUPON.into()),
            code: blank(),
            discount: RwSignal::new(PERCENT.into()),
            value: blank(),
            minimum: blank(),
            starts: blank(),
            ends: blank(),
            limit: blank(),
            errors: RwSignal::new(Fields::new()),
            error: RwSignal::new(None),
            context: StoredValue::new(context),
            saved: StoredValue::new(None),
        };
        if let Some(promotion) = promotion {
            form.fill(promotion);
        }
        form
    }

    fn fill(self, p: &Promotion) {
        let zone = self.context.try_with_value(|c| c.timezone.clone());
        let Some(zone) = zone else { return };
        self.name.try_set(p.name.clone());
        self.description
            .try_set(p.description.clone().unwrap_or_default());
        self.kind.try_set(if p.kind == AUTOMATIC {
            AUTOMATIC.into()
        } else {
            COUPON.into()
        });
        self.code.try_set(p.code.clone().unwrap_or_default());
        let (discount, value) = p.discount_input();
        self.discount.try_set(discount.to_owned());
        self.value.try_set(value);
        self.minimum.try_set(p.minimum_input());
        self.starts.try_set(to_local(&p.starts_at, &zone));
        self.ends.try_set(
            p.expires_at
                .as_deref()
                .map(|at| to_local(at, &zone))
                .unwrap_or_default(),
        );
        self.limit
            .try_set(p.usage_limit.map(|n| n.to_string()).unwrap_or_default());
        self.saved.try_set_value(Some(p.clone()));
    }

    fn fixed_currency(self) -> String {
        self.saved
            .with_value(|p| {
                p.as_ref()
                    .and_then(Promotion::discount)
                    .filter(|(_, c)| c.kind == FIXED)
                    .map(|(_, c)| text(&c.config["amount"]["currency"]))
            })
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| self.minimum_currency())
    }

    fn minimum_currency(self) -> String {
        self.saved
            .with_value(|p| p.as_ref().and_then(Promotion::rule_currency))
            .unwrap_or_else(|| self.context.with_value(|c| c.default_currency.clone()))
    }

    pub fn call(self) -> Option<Call> {
        self.call_with(&[])
    }

    /// The write for this form. `partial` names fields whose inputs hold a partial value.
    pub fn call_with(self, partial: &[&str]) -> Option<Call> {
        self.errors.set(Fields::new());
        self.error.set(None);
        let saved = self.saved.get_value();
        let zone = self.context.with_value(|c| c.timezone.clone());
        let read = |field: RwSignal<String>| field.get_untracked().trim().to_owned();
        let mut found = Fields::new();
        let mut refuse = |field: &str, key: &'static str| {
            found.insert(field.into(), t(key).into());
        };

        let name = read(self.name);
        if name.is_empty() || name.chars().count() > 255 {
            refuse("name", "delivery.name_invalid");
        }
        let description = read(self.description);
        if description.chars().count() > 255 {
            refuse("description", "promotion.description_invalid");
        }
        let kind = self.kind.get_untracked();
        let code = (kind == COUPON).then(|| read(self.code));
        if code
            .as_ref()
            .is_some_and(|c| c.is_empty() || c.chars().count() > 64)
        {
            refuse("code", "promotion.code_invalid");
        }

        let discount = self.discount.get_untracked();
        let value = read(self.value);
        let actions_changed = saved
            .as_ref()
            .is_none_or(|p| p.discount_input() != (discount.as_str(), value.clone()));
        let mut actions: Vec<Value> = saved
            .iter()
            .flat_map(|p| &p.actions)
            .map(Action::input)
            .collect();
        if actions_changed {
            let own = saved.as_ref().and_then(Promotion::discount).map(|(i, _)| i);
            let others = saved.as_ref().is_some_and(Promotion::other_actions);
            if value.is_empty() && others {
                if let Some(i) = own {
                    actions.remove(i);
                }
            } else {
                let calculator = if discount == FIXED {
                    if !is_price(&value) || is_zero(&value) {
                        refuse("actions", "promotion.amount_invalid");
                    }
                    json!({ "kind": FIXED, "config": { "amount": api::money(&value, &self.fixed_currency()) } })
                } else {
                    if !is_percent(&value) {
                        refuse("actions", "promotion.percent_invalid");
                    }
                    json!({ "kind": PERCENT, "config": { "percent": value } })
                };
                let action = json!({ "kind": "order_discount", "calculator": calculator });
                match own {
                    Some(i) => actions[i] = action,
                    None => actions.insert(0, action),
                }
            }
        }

        let minimum = read(self.minimum);
        let rules_changed = saved.as_ref().is_none_or(|p| p.minimum_input() != minimum);
        let stored = saved.as_ref().and_then(Promotion::minimum);
        let mut rules: Vec<Value> = saved
            .iter()
            .flat_map(|p| &p.rules)
            .filter(|r| r.kind != "item_total")
            .map(Rule::input)
            .collect();
        let mut config =
            stored.map_or_else(|| json!({ "operator_min": "gte" }), |r| r.config.clone());
        if !minimum.is_empty() {
            if !is_price(&minimum) {
                refuse("rules", "product.price_invalid");
            }
            config["amount_min"] = json!(minimum);
            rules.push(json!({ "kind": "item_total", "config": config }));
        } else if config.get("amount_max").is_some() {
            // Clearing the minimum keeps a maximum the form does not show.
            config["amount_min"] = json!("0");
            config["operator_min"] = json!("gte");
            rules.push(json!({ "kind": "item_total", "config": config }));
        }

        for (field, _, key) in PARTIAL {
            if partial.contains(&field) {
                refuse(field, key);
            }
        }

        let mut when = |field: &str, input: String, before: Option<&str>| {
            let input = optional(&input)?;
            // An untouched time keeps its stored seconds.
            if let Some(before) = before.filter(|b| to_local(b, &zone) == input) {
                return Some(before.to_owned());
            }
            let utc = to_utc(input, &zone);
            if utc.is_none() {
                refuse(field, "promotion.date_invalid");
            }
            utc
        };
        let starts = when(
            "starts_at",
            read(self.starts),
            saved.as_ref().map(|p| p.starts_at.as_str()),
        );
        let ends = when(
            "expires_at",
            read(self.ends),
            saved.as_ref().and_then(|p| p.expires_at.as_deref()),
        );
        if let (Some(start), Some(end)) = (&starts, &ends)
            && minutes(end) < minutes(start)
        {
            refuse("expires_at", "promotion.end_invalid");
        }

        let limit = read(self.limit);
        let limit = optional(&limit).and_then(|raw| {
            let limit = whole(raw).filter(|n| *n > 0);
            if limit.is_none() {
                refuse("usage_limit", "promotion.limit_invalid");
            }
            limit
        });

        if invalid(self.errors, self.error, found, t("promotion.save_error")) {
            return None;
        }
        let mut body = json!({
            "name": name,
            "description": optional(&description),
            "kind": kind,
            "code": code,
            "starts_at": starts,
            "expires_at": ends,
            "usage_limit": limit,
        });
        // Omitted lists stay as stored, so an unrelated edit cannot rewrite them.
        if rules_changed {
            body["rules"] = json!(rules);
        }
        if actions_changed {
            body["actions"] = json!(actions);
        }
        Some(match saved {
            Some(p) => Call::new("PATCH", promotion_path(&p.id), Some(body)),
            None => Call::new("POST", "/promotions", Some(body)),
        })
    }

    pub async fn submit(self, api: &StoreClient) -> Option<Promotion> {
        let partial: Vec<&str> = PARTIAL
            .iter()
            .filter(|(_, id, _)| bad_input(id))
            .map(|(field, ..)| *field)
            .collect();
        let call = self.call_with(&partial)?;
        match call.send::<Promotion>(api).await {
            Ok(promotion) => {
                self.fill(&promotion);
                Some(promotion)
            }
            Err(err) => {
                let message = t("promotion.save_error");
                if err.code() == "code_taken" {
                    self.errors.try_set(Fields::from([(
                        "code".into(),
                        t("error.code_taken").into(),
                    )]));
                    self.error.try_set(Some(message.into()));
                } else {
                    self.errors.try_set(field_errors(&err));
                    self.error
                        .try_set(Some(promotion_error(&err, message, &SHOWN)));
                }
                None
            }
        }
    }

    fn fields(self, busy: RwSignal<bool>) -> impl IntoView + use<> {
        let err = move |key: &'static str| error_for(self.errors, key);
        let creating = self.saved.with_value(Option::is_none);
        let hidden = self
            .saved
            .with_value(|p| p.as_ref().is_some_and(Promotion::has_hidden));
        let fixed = format!("{} ({})", t("promotion.amount"), self.fixed_currency());
        let value_label = move || {
            if self.discount.get() == FIXED {
                fixed.clone()
            } else {
                t("promotion.percent").to_owned()
            }
        };
        let minimum = format!(
            "{} ({}) {}",
            t("promotion.minimum"),
            self.minimum_currency(),
            t("payments.optional")
        );
        let zone =
            t("promotion.zone").replace("{zone}", &self.context.with_value(|c| c.timezone.clone()));
        view! {
            <Banner message=self.error/>
            <Show when=move || creating && self.name.with(String::is_empty) && self.value.with(String::is_empty)>
                <p class="eu-label">{t("promotion.help")}</p>
            </Show>
            <TextField id="promotion-name" label=t("promotion.name") value=self.name disabled=busy error=err("name")/>
            <TextField id="promotion-description" label=t("payments.description") value=self.description disabled=busy error=err("description")/>
            <Choices
                name="promotion-kind"
                legend=t("promotion.trigger")
                value=self.kind
                choices=vec![(AUTOMATIC.into(), t("promotion.automatic").into()), (COUPON.into(), t("promotion.coupon").into())]
                disabled=busy
                error=err("kind")
            />
            <Show when=move || self.kind.get() == COUPON>
                <TextField id="promotion-code" label=t("promotion.code") value=self.code disabled=busy error=err("code")/>
            </Show>
            <Choices
                name="promotion-discount"
                legend=t("promotion.discount")
                value=self.discount
                choices=vec![(PERCENT.into(), t("promotion.percentage").into()), (FIXED.into(), t("promotion.fixed").into())]
                disabled=busy
            />
            {hidden.then(|| view! { <p class="eu-label">{t("promotion.hidden")}</p> })}
            <div class="pair">
                <TextField id="promotion-value" label=value_label value=self.value disabled=busy error=err("actions")/>
                <TextField id="promotion-minimum" label=minimum value=self.minimum disabled=busy error=err("rules")/>
            </div>
            <div class="pair wide">
                <PartialField id="promotion-starts" label=t("promotion.starts_optional") kind="datetime-local" value=self.starts disabled=busy error=err("starts_at")/>
                <PartialField id="promotion-ends" label=t("promotion.ends_optional") kind="datetime-local" value=self.ends disabled=busy error=err("expires_at")/>
            </div>
            <p class="eu-label">{zone}</p>
            <PartialField id="promotion-limit" label=t("promotion.limit_optional") kind="number" value=self.limit disabled=busy error=err("usage_limit")/>
        }
    }
}

pub fn promotion_rows(
    rows: Vec<Promotion>,
    href: &dyn Fn(&str) -> String,
    timezone: &str,
) -> impl IntoView + use<> {
    let body = rows
        .into_iter()
        .map(|p| {
            let link = href(&format!("promotions/{}", encode(&p.id)));
            let (trigger, usage) = (p.trigger(), p.usage());
            let ends = p
                .expires_at
                .as_deref()
                .map_or_else(|| t("options.none").into(), |at| date(at, timezone));
            view! {
                <tr>
                    <td><a class="clamp" href=link>{p.name}</a></td>
                    <td>{trigger}</td>
                    <td><span class="clamp">{p.code.unwrap_or_else(|| t("options.none").into())}</span></td>
                    <td><Badge status=p.state/></td>
                    <td class="num">{usage}</td>
                    <td><span class="eu-label">{date(&p.starts_at, timezone)}</span></td>
                    <td><span class="eu-label">{ends}</span></td>
                </tr>
            }
        })
        .collect_view();
    view! {
        <Table columns=vec![
            t("col.name"),
            t("promotion.trigger"),
            t("promotion.code_col"),
            t("promotion.state"),
            t("promotion.usage"),
            t("promotion.starts"),
            t("promotion.ends"),
        ]>{body}</Table>
    }
}

pub fn promotions_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let writable = Promotion::can_edit(&tenant.permissions);
    let taxes = tenant.permissions.can("read_settings");
    let query = use_query_map();
    let deleted = take_flag("deleted");
    let notice = RwSignal::new(deleted.then(|| t("promotion.deleted").to_owned()));
    let creating = Memo::new(move |_| writable && query.with(|q| q.get("new").is_some()));
    let input = RwSignal::new(String::new());
    let search = RwSignal::new(String::new());
    let cursor = RwSignal::new(None::<String>);
    let filtered =
        Signal::derive(move || !search.with(String::is_empty) || cursor.with(Option::is_some));
    let list = load_with(tenant.api.clone(), move |api| {
        let path = promotions_path(&search.get(), cursor.get().as_deref());
        async move { api.get::<Page<Promotion>>(&path).await }
    });
    let context = load_with(
        tenant.api.clone(),
        |api| async move { api::context(&api).await },
    );
    let store = StoredValue::new(tenant.api.store_id().to_owned());
    let href = move |path: &str| store.with_value(|s| store_href(s, path));
    let create =
        move || view! { <LinkButton href=href("promotions?new") label=t("promotion.create")/> };
    let shown = list_action(list, writable, filtered);
    let nav = StoredValue::new(ctx);
    let go = move |to: &str| nav.with_value(|ctx| ctx.navigate(href(to)));
    let api = StoredValue::new(tenant.api.clone());
    let busy = RwSignal::new(false);
    let close = move || {
        view! {
            <Button variant=ButtonVariant::Outline disabled=busy on_click=Callback::new(move |_| go("promotions"))>
                {t("common.close_form")}
            </Button>
        }
    };

    let form_view = move || {
        if !creating.get() {
            return None;
        }
        notice.set(None);
        let setup = load_with(
            api.get_value(),
            |api| async move { api::context(&api).await },
        );
        Some(view! {
            <Card title=t("promotion.create")>
                {setup.view_as(None, t("promotion.loading"), t("promotion.load_error"), move |context: Context| {
                    let form = PromotionForm::new(None, context);
                    view! {
                        <form
                            class="stack"
                            aria-label=t("promotion.create")
                            novalidate
                            on:submit=move |event| {
                                event.prevent_default();
                                if busy.get_untracked() {
                                    return;
                                }
                                busy.set(true);
                                let api = api.get_value();
                                spawn_write(async move {
                                    let created = form.submit(&api).await;
                                    busy.try_set(false);
                                    if let Some(promotion) = created {
                                        list.restart(cursor);
                                        if creating.try_get_untracked() == Some(true) {
                                            go(&format!("promotions/{}?created", encode(&promotion.id)));
                                        }
                                    }
                                });
                            }
                        >
                            {form.fields(busy)}
                            <div class="actions">
                                {close()}
                                <Button submit=true loading=busy>
                                    {move || if busy.get() { t("promotion.creating") } else { t("promotion.create") }}
                                </Button>
                            </div>
                        </form>
                    }
                })}
                <Show when=move || !setup.state.with(|s| matches!(s, Some(Ok(_))))>
                    <div class="actions">{close()}</div>
                </Show>
            </Card>
        })
    };

    view! {
        <div class="stack page">
            <Header title=t("promotions.title")>
                {taxes.then(|| view! { <LinkButton href=href(crate::settings_taxes::PAGE) label=t("promotions.taxes") outline=true/> })}
                {move || (shown.get() && !creating.get()).then(create)}
            </Header>
            <Banner message=notice tone="success"/>
            {form_view}
            <form
                class="search"
                role="search"
                on:submit=move |event| {
                    event.prevent_default();
                    let term = input.get_untracked().trim().to_owned();
                    if term == search.get_untracked() && cursor.with_untracked(Option::is_none) {
                        list.reload();
                    } else {
                        cursor.set(None);
                        search.set(term);
                    }
                }
            >
                <TextField id="search" label=t("promotions.search") value=input kind="search"/>
                <Button variant=ButtonVariant::Outline submit=true>{t("promotions.search_submit")}</Button>
            </form>
            {context.view_as(Some(7), t("promotions.loading"), t("promotions.error"), move |context| {
                list.view_as(Some(7), t("promotions.loading"), t("promotions.error"), move |page: Page<Promotion>| {
                    if page.data.is_empty() && cursor.with_untracked(Option::is_none) {
                        if filtered.get_untracked() {
                            return view! { <EmptyState heading=t("common.no_match") body=t("common.no_match_body")/> }.into_any();
                        }
                        return view! {
                            <EmptyState heading=t("promotions.empty") body=t("promotions.empty_body")>
                                {move || (writable && !creating.get()).then(create)}
                            </EmptyState>
                        }
                        .into_any();
                    }
                    view! {
                        <p class="eu-label">{items(page.data.len())}</p>
                        {promotion_rows(page.data, &href, &context.timezone)}
                        <Pager cursor=cursor next=page.meta.next_cursor/>
                    }
                    .into_any()
                })
            })}
        </div>
    }
}

/// The read-only values of a promotion.
pub fn promotion_details(p: &Promotion, context: &Context) -> impl IntoView + use<> {
    details(p, context, p.has_hidden())
}

fn details(p: &Promotion, context: &Context, hidden: bool) -> impl IntoView + use<> {
    let row = |label: &'static str, value: AnyView| {
        view! { <div><dt class="eu-label">{label}</dt><dd class="num breakable">{value}</dd></div> }
    };
    let none = || t("options.none").into_any();
    let discount = match p.discount() {
        Some((_, c)) if c.kind == FIXED => view! {
            <MoneyText amount=text(&c.config["amount"]["amount"]) currency=text(&c.config["amount"]["currency"])/>
        }
        .into_any(),
        Some((_, c)) => format!("{}%", text(&c.config["percent"])).into_any(),
        None => none(),
    };
    let minimum = match p.minimum() {
        Some(r) => view! {
            <MoneyText
                amount=text(&r.config["amount_min"])
                currency=p.rule_currency().unwrap_or_else(|| context.default_currency.clone())
            />
        }
        .into_any(),
        None => none(),
    };
    let ends = p
        .expires_at
        .as_deref()
        .map_or_else(none, |at| date(at, &context.timezone).into_any());
    view! {
        {p.description.clone().map(|d| view! { <p>{d}</p> })}
        <dl class="totals">
            {row(t("promotion.trigger"), p.trigger().into_any())}
            {row(t("promotion.discount"), discount)}
            {row(t("promotion.minimum"), minimum)}
            {row(t("promotion.usage"), p.usage().into_any())}
            {row(t("promotion.starts"), date(&p.starts_at, &context.timezone).into_any())}
            {row(t("promotion.ends"), ends)}
        </dl>
        {hidden.then(|| view! { <p class="eu-label">{t("promotion.hidden")}</p> })}
    }
}

pub fn promotion_page(ctx: RouteCtx) -> impl IntoView {
    let tenant = tenant(&ctx);
    let path = promotion_path(ctx.id.as_deref().unwrap_or_default());
    let detail = load_with(tenant.api.clone(), move |api| {
        let path = path.clone();
        async move {
            let promotion = api.get::<Promotion>(&path).await?;
            Ok((api::context(&api).await?, promotion))
        }
    });
    let created = take_flag("created");
    let permissions = tenant.permissions.clone();
    let api = StoredValue::new(tenant.api.clone());
    let nav = StoredValue::new(ctx);
    let back = tenant.href("promotions");
    let deleted = StoredValue::new(tenant.href("promotions?deleted"));
    view! {
        <div class="stack page">
            <a href=back class="back">{t("promotion.back")}</a>
            {detail.record_as(t("promotion.loading"), t("promotion.load_error"), move |(context, promotion): (Context, Promotion)| {
                let current = RwSignal::new(promotion.clone());
                let context = StoredValue::new(context);
                let heading = move || current.with(|p| view! {
                    <div class="stack tight">
                        <h1>{p.name.clone()}</h1>
                        <div class="actions start">
                            <Badge status=p.state.clone()/>
                            {p.code.clone().map(|code| view! { <Copyable value=code label=t("promotion.copy_code")/> })}
                        </div>
                    </div>
                });
                let shown = move |note: bool| move || current.with(|p| context.with_value(|c| details(p, c, note && p.has_hidden())));
                if !Promotion::can_edit(&permissions) {
                    return view! {
                        <header class="page-header top">{heading}</header>
                        <Card title=t("promotion.record")>{shown(true)}</Card>
                    }
                    .into_any();
                }
                let form = PromotionForm::new(Some(&promotion), context.get_value());
                let busy = RwSignal::new(false);
                let deleting = RwSignal::new(false);
                let notice = RwSignal::new(created.then(|| saved(t("promotion.record"))));
                let delete_error = RwSignal::new(None::<String>);
                let confirm = RwSignal::new(false);
                let on_delete = Callback::new(move |()| {
                    if busy.get_untracked() {
                        return;
                    }
                    busy.set(true);
                    deleting.set(true);
                    notice.set(None);
                    delete_error.set(None);
                    let api = api.get_value();
                    let path = current.with_untracked(|p| promotion_path(&p.id));
                    spawn_write(async move {
                        let result = Call::new("DELETE", path, None).send::<Value>(&api).await;
                        if busy.is_disposed() {
                            return;
                        }
                        busy.set(false);
                        deleting.set(false);
                        match result {
                            Ok(_) => nav.with_value(|ctx| ctx.navigate(deleted.get_value())),
                            Err(err) if err.code() == "promotion_already_used" => {
                                current.update(|p| p.can_be_deleted = false);
                            }
                            Err(err) => delete_error.set(Some(promotion_error(&err, t("promotion.delete_error"), &[]))),
                        }
                    });
                });
                let saving = Signal::derive(move || busy.get() && !deleting.get());
                let keys = permissions.clone();
                let deletable = Memo::new(move |_| current.with(|p| p.can_delete(&keys)));
                view! {
                    <form
                        class="stack"
                        aria-label=t("promotion.save")
                        novalidate
                        on:submit=move |event| {
                            event.prevent_default();
                            if busy.get_untracked() {
                                return;
                            }
                            busy.set(true);
                            notice.set(None);
                            delete_error.set(None);
                            let api = api.get_value();
                            spawn_write(async move {
                                let next = form.submit(&api).await;
                                if busy.is_disposed() {
                                    return;
                                }
                                busy.set(false);
                                if let Some(next) = next {
                                    current.set(next);
                                    notice.set(Some(saved(t("promotion.record"))));
                                }
                            });
                        }
                    >
                        <header class="page-header top">
                            {heading}
                            <div class="actions">
                                <Button submit=true disabled=busy loading=saving>
                                    {move || if saving.get() { t("promotion.saving") } else { t("promotion.save") }}
                                </Button>
                            </div>
                        </header>
                        <Banner message=notice tone="success"/>
                        <div class="editor">
                            <div class="stack">
                                <Card title=t("promotion.record")>{form.fields(busy)}</Card>
                            </div>
                            <div class="stack">
                                <Card title=t("card.status")>
                                    {shown(false)}
                                    <div class="stack divider">
                                        <Banner message=delete_error/>
                                        <Show
                                            when=move || deletable.get()
                                            fallback=|| view! { <p class="muted">{t("error.promotion_already_used")}</p> }
                                        >
                                            <div>
                                                <Button variant=ButtonVariant::Destructive disabled=busy loading=deleting on_click=Callback::new(move |_| confirm.set(true))>
                                                    {t("promotion.delete")}
                                                </Button>
                                            </div>
                                        </Show>
                                    </div>
                                </Card>
                            </div>
                        </div>
                    </form>
                    <ConfirmDialog
                        open=confirm
                        title=t("promotion.delete")
                        message=t("promotion.delete_confirm")
                        confirm_label=t("promotion.delete")
                        dismiss_label=t("promotion.keep")
                        destructive=true
                        on_confirm=on_delete
                    />
                }
                .into_any()
            })}
        </div>
    }
}
