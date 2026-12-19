//! 402 challenge handling (#438).
//!
//! Mirrors `packages/client/src/challenge.ts` (offer from a 402),
//! `packages/client/src/offer-checks.ts` (per-offer checks), and the offer
//! branch of `packages/core/src/router.ts` (model choice). The caller passes
//! the status and the headers of one response; the module does no I/O and does
//! not depend on an HTTP client.
//!
//! Not ported yet, so the matching acceptance criteria are open:
//! - `TOLLWAY-QUOTE` handling (`invalid-quote`).
//! - `bindOfferToBody` and the body-digest resource rule.
//! - The offer hash in `spec/vectors/offers.json`.
//! - `resourceIdentity` from `receipt-binding.ts`: the URL is compared exactly,
//!   without its fragment, which is stricter than the TS rule.
//! - Asset equality between x402 and MPP charge compares the strings as given;
//!   the TS compares contract addresses. A mismatch is refused, never guessed.
//! - The CAIP-2 name for mainnet (`stellar:pubnet`) and the MPP charge network
//!   name are taken from the MPP channel table and need checking against TS.

use std::collections::BTreeMap;
use std::fmt;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_json::Value;

use crate::x402::PAYMENT_REQUIRED_HEADER;

/// Settlement models, listed in the router's preference order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettlementModel {
    X402,
    MppCharge,
    MppChannel,
}

/// The router's preference order: cheapest accountable model first.
pub const PREFERENCE_ORDER: [SettlementModel; 3] = [
    SettlementModel::X402,
    SettlementModel::MppCharge,
    SettlementModel::MppChannel,
];

impl SettlementModel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X402 => "x402",
            Self::MppCharge => "mpp-charge",
            Self::MppChannel => "mpp-channel",
        }
    }
}

/// The Stellar networks a client settles on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StellarNetwork {
    Testnet,
    Mainnet,
}

impl StellarNetwork {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Testnet => "testnet",
            Self::Mainnet => "mainnet",
        }
    }

    /// The CAIP-2 name that x402 requirements and MPP charge challenges use.
    fn caip2(self) -> &'static str {
        match self {
            Self::Testnet => "stellar:testnet",
            Self::Mainnet => "stellar:pubnet",
        }
    }

    /// The network names an MPP channel challenge may use.
    fn mpp_channel_names(self) -> &'static [&'static str] {
        match self {
            Self::Testnet => &["testnet", "stellar:testnet"],
            Self::Mainnet => &["public", "stellar:pubnet"],
        }
    }
}

/// A refusal. `code` is the stable TS code: `payment-failed`,
/// `offer-network-mismatch`, `offer-rejected` (with `check` naming the check),
/// or `no-viable-model`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeError {
    pub code: &'static str,
    pub check: Option<&'static str>,
    pub message: String,
}

impl ChallengeError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            check: None,
            message: message.into(),
        }
    }

    fn rejected(check: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code: "offer-rejected",
            check: Some(check),
            message: format!("offer rejected by check \"{check}\": {}", detail.into()),
        }
    }
}

impl fmt::Display for ChallengeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ChallengeError {}

pub type ChallengeResult<T> = std::result::Result<T, ChallengeError>;

/// One offer a 402 makes: a single payee, asset and network, and the models
/// the service accepts for it, in the service's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentOffer {
    pub resource: String,
    /// Integer string in the asset's smallest unit.
    pub amount: String,
    pub asset: String,
    pub pay_to: String,
    pub network: StellarNetwork,
    pub models: Vec<SettlementModel>,
}

/// Values of `name` in `headers`, matched case-insensitively, in order.
pub fn header_values<'a>(headers: &[(&'a str, &'a str)], name: &str) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| *value)
        .collect()
}

fn is_integer_string(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
}

fn amount_value(value: &str) -> Option<u128> {
    if is_integer_string(value) {
        value.parse().ok()
    } else {
        None
    }
}

/// Decodes a `PAYMENT-REQUIRED` value: standard base64 (never URL-safe) of JSON.
pub fn decode_payment_required(value: &str) -> std::result::Result<Value, String> {
    let bytes = STANDARD
        .decode(value)
        .map_err(|e| format!("not standard base64: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("not JSON: {e}"))
}

/// Checks the x402 V2 shape: version 2, and every requirement has the fields
/// the offer is built from, with integer amounts and a positive timeout.
fn validate_x402(decoded: &Value) -> std::result::Result<(), String> {
    if decoded.get("x402Version").and_then(Value::as_u64) != Some(2) {
        return Err("x402Version must be 2".into());
    }
    let accepts = decoded
        .get("accepts")
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
        .ok_or("accepts must be a non-empty array")?;
    for (index, requirement) in accepts.iter().enumerate() {
        for field in ["scheme", "network", "asset", "payTo"] {
            match requirement.get(field).and_then(Value::as_str) {
                Some(text) if !text.is_empty() => {}
                _ => {
                    return Err(format!(
                        "accepts[{index}].{field} must be a non-empty string"
                    ))
                }
            }
        }
        match requirement.get("amount").and_then(Value::as_str) {
            Some(amount) if is_integer_string(amount) => {}
            _ => {
                return Err(format!(
                    "accepts[{index}].amount must be an integer string in base units"
                ))
            }
        }
        match requirement.get("maxTimeoutSeconds").and_then(Value::as_u64) {
            Some(seconds) if seconds > 0 => {}
            _ => {
                return Err(format!(
                    "accepts[{index}].maxTimeoutSeconds must be a positive integer"
                ))
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Terms {
    amount: String,
    asset: String,
    pay_to: String,
}

/// The first x402 `exact` option on `network`, when x402 is offered for it.
fn x402_terms(
    headers: &[(&str, &str)],
    resource: &str,
    network: StellarNetwork,
) -> ChallengeResult<Option<Terms>> {
    let Some(value) = header_values(headers, PAYMENT_REQUIRED_HEADER)
        .first()
        .copied()
    else {
        return Ok(None);
    };
    let decoded = decode_payment_required(value).map_err(|reason| {
        ChallengeError::new(
            "payment-failed",
            format!(
                "the {PAYMENT_REQUIRED_HEADER} header from {resource} is not valid x402: {reason}"
            ),
        )
    })?;
    validate_x402(&decoded).map_err(|reason| {
        ChallengeError::new(
            "payment-failed",
            format!(
                "the {PAYMENT_REQUIRED_HEADER} header from {resource} is not an x402 V2 challenge: {reason}"
            ),
        )
    })?;
    let caip2 = network.caip2();
    let option = decoded["accepts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|option| option["scheme"] == "exact" && option["network"] == caip2);
    Ok(option.map(|option| Terms {
        amount: option["amount"].as_str().unwrap_or_default().to_string(),
        asset: option["asset"].as_str().unwrap_or_default().to_string(),
        pay_to: option["payTo"].as_str().unwrap_or_default().to_string(),
    }))
}

/// One parsed `WWW-Authenticate` challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Challenge {
    scheme: String,
    params: BTreeMap<String, String>,
}

/// RFC 9110 `tchar`.
fn is_tchar(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

fn skip_spaces(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
}

fn token_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && is_tchar(bytes[i]) {
        i += 1;
    }
    i
}

/// Reads the `name=value` parameters of one challenge from `i`. Returns the
/// index where the next challenge starts, or `None` when the value is malformed.
fn parse_params(
    bytes: &[u8],
    mut i: usize,
    params: &mut BTreeMap<String, String>,
) -> Option<usize> {
    loop {
        let j = skip_spaces(bytes, i);
        if j >= bytes.len() {
            return Some(j);
        }
        if bytes[j] == b',' {
            // After a comma, `name=` is another parameter; anything else starts a new challenge.
            let k = skip_spaces(bytes, j + 1);
            let end = token_end(bytes, k);
            if end > k && bytes.get(skip_spaces(bytes, end)) == Some(&b'=') {
                i = k;
                continue;
            }
            return Some(k);
        }
        let end = token_end(bytes, j);
        if end == j || bytes.get(skip_spaces(bytes, end)) != Some(&b'=') {
            return Some(j);
        }
        let name = std::str::from_utf8(&bytes[j..end])
            .ok()?
            .to_ascii_lowercase();
        let mut p = skip_spaces(bytes, skip_spaces(bytes, end) + 1);
        let value = if bytes.get(p).copied() == Some(b'"') {
            p += 1;
            let mut out = Vec::new();
            loop {
                match bytes.get(p).copied() {
                    None => return None,
                    Some(b'"') => {
                        p += 1;
                        break;
                    }
                    Some(b'\\') => {
                        out.push(*bytes.get(p + 1)?);
                        p += 2;
                    }
                    Some(byte) => {
                        out.push(byte);
                        p += 1;
                    }
                }
            }
            String::from_utf8(out).ok()?
        } else {
            let start = p;
            p = token_end(bytes, p);
            if p == start {
                return None;
            }
            String::from_utf8(bytes[start..p].to_vec()).ok()?
        };
        params.insert(name, value);
        i = p;
    }
}

/// Parses one `WWW-Authenticate` value into challenges. A malformed challenge
/// ends the parse; the challenges before it are kept.
fn parse_challenges(value: &str) -> Vec<Challenge> {
    let bytes = value.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    loop {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        i = token_end(bytes, i);
        if i == start {
            break;
        }
        let mut challenge = Challenge {
            scheme: value[start..i].to_string(),
            params: BTreeMap::new(),
        };
        let Some(next) = parse_params(bytes, i, &mut challenge.params) else {
            break;
        };
        out.push(challenge);
        i = next;
    }
    out
}

/// Decodes an MPP `request` parameter: unpadded base64url of JSON, as `mppx` encodes it.
fn decode_mpp_request(value: &str) -> Option<Value> {
    let bytes = URL_SAFE_NO_PAD.decode(value).ok()?;
    serde_json::from_slice(&bytes).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChargeRequest {
    amount: String,
    currency: String,
    recipient: String,
}

/// A Stellar `charge` request, when it names this network.
fn charge_request(request: &Value, network: StellarNetwork) -> Option<ChargeRequest> {
    let amount = request["amount"]
        .as_str()
        .filter(|a| is_integer_string(a))?;
    let currency = request["currency"].as_str().filter(|c| !c.is_empty())?;
    let recipient = request["recipient"].as_str().filter(|r| !r.is_empty())?;
    // The charge settler needs the network named, so a challenge without it is not payable here.
    if request["methodDetails"]["network"].as_str()? != network.caip2() {
        return None;
    }
    Some(ChargeRequest {
        amount: amount.to_string(),
        currency: currency.to_string(),
        recipient: recipient.to_string(),
    })
}

/// The amount of a Stellar `channel` request, when it names a network for this client.
fn channel_amount(request: &Value, network: StellarNetwork) -> Option<String> {
    let amount = request["amount"]
        .as_str()
        .filter(|a| is_integer_string(a))?;
    request["channel"].as_str().filter(|c| !c.is_empty())?;
    let named = request["methodDetails"]["network"].as_str()?;
    network
        .mpp_channel_names()
        .contains(&named)
        .then(|| amount.to_string())
}

#[derive(Debug, Default)]
struct MppOffers {
    charge: Option<ChargeRequest>,
    channel_amount: Option<String>,
}

/// The Stellar charge and channel terms in the `WWW-Authenticate: Payment`
/// challenges of a 402. Other schemes are ignored, and a challenge that does
/// not parse is skipped rather than failing the whole response.
fn read_mpp(headers: &[(&str, &str)], network: StellarNetwork) -> MppOffers {
    let mut found = MppOffers::default();
    for value in header_values(headers, "WWW-Authenticate") {
        for challenge in parse_challenges(value) {
            if !challenge.scheme.eq_ignore_ascii_case("payment") {
                continue;
            }
            if challenge.params.get("method").map(String::as_str) != Some("stellar") {
                continue;
            }
            let Some(request) = challenge
                .params
                .get("request")
                .and_then(|encoded| decode_mpp_request(encoded))
            else {
                continue;
            };
            match challenge.params.get("intent").map(String::as_str) {
                Some("charge") if found.charge.is_none() => {
                    found.charge = charge_request(&request, network);
                }
                Some("channel") if found.channel_amount.is_none() => {
                    found.channel_amount = channel_amount(&request, network);
                }
                _ => {}
            }
        }
    }
    found
}

/// Builds the offer a 402 makes for `resource` on `network`. Fails with
/// `payment-failed` when the status is not 402, when a challenge is malformed,
/// when no challenge fits the network, or when x402 and MPP disagree on terms.
pub fn offer_from_response(
    status: u16,
    headers: &[(&str, &str)],
    resource: &str,
    network: StellarNetwork,
) -> ChallengeResult<PaymentOffer> {
    if status != 402 {
        return Err(ChallengeError::new(
            "payment-failed",
            format!("{resource} answered {status}, not 402"),
        ));
    }
    let x402 = x402_terms(headers, resource, network)?;
    let mpp = read_mpp(headers, network);

    let mut models = Vec::new();
    if x402.is_some() {
        models.push(SettlementModel::X402);
    }
    let mut terms = x402;
    if let Some(charge) = mpp.charge {
        terms = match terms {
            Some(existing) => {
                if existing.amount != charge.amount
                    || existing.pay_to != charge.recipient
                    || existing.asset != charge.currency
                {
                    return Err(ChallengeError::new(
                        "payment-failed",
                        format!(
                            "the 402 from {resource} asks for different terms over x402 and MPP charge; refusing to pick one"
                        ),
                    ));
                }
                Some(existing)
            }
            None => Some(Terms {
                amount: charge.amount,
                asset: charge.currency,
                pay_to: charge.recipient,
            }),
        };
        models.push(SettlementModel::MppCharge);
    }
    if let Some(channel) = mpp.channel_amount {
        let Some(existing) = terms.as_ref() else {
            return Err(ChallengeError::new(
                "payment-failed",
                format!("the 402 from {resource} offers only an MPP channel, which names no payee or asset"),
            ));
        };
        if channel != existing.amount {
            return Err(ChallengeError::new(
                "payment-failed",
                format!(
                    "the 402 from {resource} asks for {channel} over an MPP channel and {} otherwise",
                    existing.amount
                ),
            ));
        }
        models.push(SettlementModel::MppChannel);
    }
    let Some(terms) = terms else {
        return Err(ChallengeError::new(
            "payment-failed",
            format!(
                "the 402 from {resource} has no x402 or MPP challenge for Stellar {}",
                network.as_str()
            ),
        ));
    };
    Ok(PaymentOffer {
        resource: resource.to_string(),
        amount: terms.amount,
        asset: terms.asset,
        pay_to: terms.pay_to,
        network,
        models,
    })
}

/// The `Payment` credential in an `Authorization` header, if one is present:
/// the first comma-separated segment whose scheme is `Payment` (any case).
pub fn mpp_authorization(headers: &[(&str, &str)]) -> Option<String> {
    header_values(headers, "Authorization")
        .into_iter()
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .find(|segment| {
            segment
                .get(..8)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("payment "))
        })
        .map(str::to_string)
}

/// Per-client offer checks (`OfferChecks` in `offer-checks.ts`). Every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OfferChecks {
    /// Largest amount per asset. When set, an asset with no entry is refused.
    pub max_amount: Option<BTreeMap<String, String>>,
    /// Exact-string payee allowlist.
    pub allowed_payees: Option<Vec<String>>,
    /// Exact-string asset allowlist.
    pub allowed_assets: Option<Vec<String>>,
    /// The network offers must name. Defaults to the client's network.
    pub require_network: Option<StellarNetwork>,
    /// Accept a zero amount. Off by default: a free offer that still asks for a signature is more likely a probe.
    pub allow_zero_amount: bool,
}

/// Validates a configuration once, when the client is built. Returns the message for the first bad field.
pub fn validate_offer_checks(
    checks: &OfferChecks,
    client_network: StellarNetwork,
) -> std::result::Result<(), String> {
    if let Some(max) = &checks.max_amount {
        for (asset, ceiling) in max {
            if asset.is_empty() {
                return Err("offerChecks.maxAmount has an empty asset key".into());
            }
            if !is_integer_string(ceiling) {
                return Err(format!(
                    "offerChecks.maxAmount[{asset:?}] must be an integer string in the asset's smallest unit, got {ceiling:?}"
                ));
            }
        }
    }
    for (field, list) in [
        ("allowedPayees", &checks.allowed_payees),
        ("allowedAssets", &checks.allowed_assets),
    ] {
        if let Some(list) = list {
            if list.iter().any(String::is_empty) {
                return Err(format!(
                    "offerChecks.{field} must be an array of non-empty strings"
                ));
            }
        }
    }
    if let Some(network) = checks.require_network {
        if network != client_network {
            return Err(format!(
                "offerChecks.requireNetwork is {:?} but the client settles on {:?}; a client can only pay offers on its own network",
                network.as_str(),
                client_network.as_str()
            ));
        }
    }
    Ok(())
}

fn resource_identity(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

fn check_structural(
    offer: &PaymentOffer,
    request_resource: &str,
    allow_zero: bool,
) -> ChallengeResult<()> {
    if offer.pay_to.trim().is_empty() {
        return Err(ChallengeError::rejected(
            "structural",
            "offer.payTo is empty",
        ));
    }
    if offer.asset.trim().is_empty() {
        return Err(ChallengeError::rejected(
            "structural",
            "offer.asset is empty",
        ));
    }
    if offer.models.is_empty() {
        return Err(ChallengeError::rejected(
            "structural",
            "offer.models is empty",
        ));
    }
    if !is_integer_string(&offer.amount) {
        return Err(ChallengeError::rejected(
            "structural",
            format!(
                "offer.amount {:?} is not an integer string in base units",
                offer.amount
            ),
        ));
    }
    if !allow_zero && amount_value(&offer.amount) == Some(0) {
        return Err(ChallengeError::rejected(
            "structural",
            "offer.amount is zero; set offerChecks.allowZeroAmount to accept free offers",
        ));
    }
    if resource_identity(&offer.resource) != resource_identity(request_resource) {
        return Err(ChallengeError::rejected(
            "structural",
            format!(
                "the offer is for \"{}\" but the agent requested \"{}\"",
                resource_identity(&offer.resource),
                resource_identity(request_resource)
            ),
        ));
    }
    Ok(())
}

/// Runs the built-in checks, then the configured ones, in the TS order:
/// structural, network, allowedAssets, maxAmount, allowedPayees. Stops at the first failure.
pub fn run_offer_checks(
    offer: &PaymentOffer,
    request_resource: &str,
    client_network: StellarNetwork,
    checks: Option<&OfferChecks>,
) -> ChallengeResult<()> {
    check_structural(
        offer,
        request_resource,
        checks.is_some_and(|c| c.allow_zero_amount),
    )?;
    let required = checks
        .and_then(|c| c.require_network)
        .unwrap_or(client_network);
    if offer.network != required {
        return Err(ChallengeError {
            code: "offer-network-mismatch",
            check: Some("network"),
            message: format!(
                "offer is for network \"{}\" but the client requires \"{}\"",
                offer.network.as_str(),
                required.as_str()
            ),
        });
    }
    let Some(checks) = checks else {
        return Ok(());
    };
    if let Some(allowed) = &checks.allowed_assets {
        if !allowed.contains(&offer.asset) {
            return Err(ChallengeError::rejected(
                "allowedAssets",
                format!(
                    "asset \"{}\" is not in the allowed-assets list",
                    offer.asset
                ),
            ));
        }
    }
    if let Some(max) = &checks.max_amount {
        let Some(ceiling) = max.get(&offer.asset) else {
            return Err(ChallengeError::rejected(
                "maxAmount",
                format!(
                    "asset \"{}\" has no maxAmount entry, and maxAmount fails closed",
                    offer.asset
                ),
            ));
        };
        let (Some(amount), Some(limit)) = (amount_value(&offer.amount), amount_value(ceiling))
        else {
            return Err(ChallengeError::rejected(
                "maxAmount",
                "the offer amount or the configured maximum is not an integer",
            ));
        };
        if amount > limit {
            return Err(ChallengeError::rejected(
                "maxAmount",
                format!(
                    "offer amount {} exceeds the maximum {ceiling} for asset \"{}\"",
                    offer.amount, offer.asset
                ),
            ));
        }
    }
    if let Some(allowed) = &checks.allowed_payees {
        if !allowed.contains(&offer.pay_to) {
            return Err(ChallengeError::rejected(
                "allowedPayees",
                format!(
                    "payee \"{}\" is not in the allowed-payees list",
                    offer.pay_to
                ),
            ));
        }
    }
    Ok(())
}

/// True when the offer passes the payee and asset allowlists. Used to skip options before the offer checks.
pub fn passes_allowlists(offer: &PaymentOffer, checks: Option<&OfferChecks>) -> bool {
    let Some(checks) = checks else {
        return true;
    };
    checks
        .allowed_payees
        .as_ref()
        .is_none_or(|list| list.contains(&offer.pay_to))
        && checks
            .allowed_assets
            .as_ref()
            .is_none_or(|list| list.contains(&offer.asset))
}

fn join_models(models: &[SettlementModel]) -> String {
    models
        .iter()
        .map(|model| model.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Picks the model for one offer: the first in the preference order that the
/// offer accepts and the policy allows. `quarantined` removes `mpp-channel`
/// (`router.ts`). Fails with `no-viable-model`.
pub fn select_model(
    offer: &PaymentOffer,
    allowed: &[SettlementModel],
    quarantined: bool,
) -> ChallengeResult<SettlementModel> {
    let effective: Vec<SettlementModel> = allowed
        .iter()
        .copied()
        .filter(|model| !(quarantined && *model == SettlementModel::MppChannel))
        .collect();
    PREFERENCE_ORDER
        .iter()
        .copied()
        .find(|model| offer.models.contains(model) && effective.contains(model))
        .ok_or_else(|| {
            ChallengeError::new(
                "no-viable-model",
                format!(
                    "offer for {} accepts [{}], policy allows [{}]",
                    offer.resource,
                    join_models(&offer.models),
                    join_models(&effective)
                ),
            )
        })
}

/// Picks the first option, in the service's order, that passes the allowlists,
/// the offer checks, and model selection. Options that fail the allowlists are
/// skipped; an option that fails a check is refused with that check's error.
pub fn select_option<'a>(
    options: &'a [PaymentOffer],
    request_resource: &str,
    client_network: StellarNetwork,
    checks: Option<&OfferChecks>,
    allowed: &[SettlementModel],
    quarantined: bool,
) -> ChallengeResult<(&'a PaymentOffer, SettlementModel)> {
    for offer in options {
        if !passes_allowlists(offer, checks) {
            continue;
        }
        run_offer_checks(offer, request_resource, client_network, checks)?;
        if let Ok(model) = select_model(offer, allowed, quarantined) {
            return Ok((offer, model));
        }
    }
    Err(ChallengeError::new(
        "no-viable-model",
        format!(
            "none of the {} options for {request_resource} is viable",
            options.len()
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD;
    use serde_json::json;

    const RESOURCE: &str = "https://api.example.com/quotes/latest";
    const PAYEE: &str = "GPAYEESKFIBHLLNBWMG6YXZIJPUKETNUEPAUU5DGKUHX5F5V5NXHSXDM";
    const ASSET: &str = "CBIELTK6YBZJU5UP2WWQEUCYKLPU6AUNZ2BQ4WWFEIE3USCIHMXQDAMA";

    fn x402_header(amount: &str, network: &str) -> String {
        let value = json!({
            "x402Version": 2,
            "resource": {"url": RESOURCE},
            "accepts": [{
                "scheme": "exact",
                "network": network,
                "asset": ASSET,
                "amount": amount,
                "payTo": PAYEE,
                "maxTimeoutSeconds": 60
            }]
        });
        STANDARD.encode(serde_json::to_vec(&value).unwrap())
    }

    fn mpp_header(intent: &str, request: &Value) -> String {
        format!(
            "Payment id=\"abc\", realm=\"x\", method=\"stellar\", intent=\"{intent}\", request=\"{}\"",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(request).unwrap())
        )
    }

    fn charge(amount: &str) -> Value {
        json!({
            "amount": amount,
            "currency": ASSET,
            "recipient": PAYEE,
            "methodDetails": {"network": "stellar:testnet"}
        })
    }

    fn offer(models: Vec<SettlementModel>) -> PaymentOffer {
        PaymentOffer {
            resource: RESOURCE.into(),
            amount: "10000000".into(),
            asset: ASSET.into(),
            pay_to: PAYEE.into(),
            network: StellarNetwork::Testnet,
            models,
        }
    }

    #[test]
    fn x402_only_offer() {
        let header = x402_header("10000000", "stellar:testnet");
        let got = offer_from_response(
            402,
            &[("PAYMENT-REQUIRED", header.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap();
        assert_eq!(got.models, vec![SettlementModel::X402]);
        assert_eq!(got.amount, "10000000");
    }

    #[test]
    fn payment_required_rejects_url_safe_and_garbage() {
        assert!(decode_payment_required("%%%not-base64%%%").is_err());
        let standard = x402_header("1", "stellar:testnet");
        let url_safe = standard.replace('+', "-").replace('/', "_");
        if url_safe != standard {
            assert!(decode_payment_required(&url_safe).is_err());
        }
    }

    #[test]
    fn non_v2_x402_is_payment_failed_naming_the_header() {
        let value = json!({"x402Version": 1, "accepts": []});
        let header = STANDARD.encode(serde_json::to_vec(&value).unwrap());
        let err = offer_from_response(
            402,
            &[("PAYMENT-REQUIRED", header.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap_err();
        assert_eq!(err.code, "payment-failed");
        assert!(err.message.contains("PAYMENT-REQUIRED"));
    }

    #[test]
    fn non_payment_www_authenticate_is_ignored() {
        let header = x402_header("10000000", "stellar:testnet");
        let headers = [
            ("PAYMENT-REQUIRED", header.as_str()),
            ("WWW-Authenticate", "Bearer realm=\"api\""),
        ];
        let got = offer_from_response(402, &headers, RESOURCE, StellarNetwork::Testnet).unwrap();
        assert_eq!(got.models, vec![SettlementModel::X402]);
    }

    #[test]
    fn mpp_charge_alone_and_disagreement_with_x402() {
        let mpp = mpp_header("charge", &charge("10000000"));
        let got = offer_from_response(
            402,
            &[("WWW-Authenticate", mpp.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap();
        assert_eq!(got.models, vec![SettlementModel::MppCharge]);

        let x402 = x402_header("20000000", "stellar:testnet");
        let err = offer_from_response(
            402,
            &[
                ("PAYMENT-REQUIRED", x402.as_str()),
                ("WWW-Authenticate", mpp.as_str()),
            ],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap_err();
        assert_eq!(err.code, "payment-failed");
    }

    #[test]
    fn channel_needs_a_payee_and_matching_amount() {
        let channel = mpp_header(
            "channel",
            &json!({"amount": "10000000", "channel": "CCHANNEL", "methodDetails": {"network": "testnet"}}),
        );
        let err = offer_from_response(
            402,
            &[("WWW-Authenticate", channel.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap_err();
        assert_eq!(err.code, "payment-failed");

        let x402 = x402_header("10000000", "stellar:testnet");
        let got = offer_from_response(
            402,
            &[
                ("PAYMENT-REQUIRED", x402.as_str()),
                ("WWW-Authenticate", channel.as_str()),
            ],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap();
        assert_eq!(
            got.models,
            vec![SettlementModel::X402, SettlementModel::MppChannel]
        );
    }

    #[test]
    fn multi_challenge_header_splits_on_scheme_tokens() {
        let charge_value = charge("10000000");
        let encoded = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&charge_value).unwrap());
        let header = format!(
            "Bearer realm=\"api\", Payment id=\"a\", method=\"stellar\", intent=\"charge\", request=\"{encoded}\""
        );
        let got = offer_from_response(
            402,
            &[("WWW-Authenticate", header.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap();
        assert_eq!(got.models, vec![SettlementModel::MppCharge]);
    }

    #[test]
    fn no_challenge_for_the_network_is_refused() {
        let header = x402_header("10000000", "stellar:pubnet");
        let err = offer_from_response(
            402,
            &[("PAYMENT-REQUIRED", header.as_str())],
            RESOURCE,
            StellarNetwork::Testnet,
        )
        .unwrap_err();
        assert_eq!(err.code, "payment-failed");
    }

    #[test]
    fn network_mismatch_has_its_own_code() {
        let mut o = offer(vec![SettlementModel::X402]);
        o.network = StellarNetwork::Mainnet;
        let err = run_offer_checks(&o, RESOURCE, StellarNetwork::Testnet, None).unwrap_err();
        assert_eq!(err.code, "offer-network-mismatch");
    }

    #[test]
    fn max_amount_fails_closed_for_unknown_asset() {
        let checks = OfferChecks {
            max_amount: Some(BTreeMap::from([("OTHER".to_string(), "1".to_string())])),
            ..Default::default()
        };
        let err = run_offer_checks(
            &offer(vec![SettlementModel::X402]),
            RESOURCE,
            StellarNetwork::Testnet,
            Some(&checks),
        )
        .unwrap_err();
        assert_eq!(err.check, Some("maxAmount"));
    }

    #[test]
    fn zero_amount_is_refused_unless_allowed() {
        let mut o = offer(vec![SettlementModel::X402]);
        o.amount = "0".into();
        assert!(run_offer_checks(&o, RESOURCE, StellarNetwork::Testnet, None).is_err());
        let checks = OfferChecks {
            allow_zero_amount: true,
            ..Default::default()
        };
        assert!(run_offer_checks(&o, RESOURCE, StellarNetwork::Testnet, Some(&checks)).is_ok());
    }

    #[test]
    fn model_choice_follows_router_order_and_quarantine() {
        let all = [
            SettlementModel::X402,
            SettlementModel::MppCharge,
            SettlementModel::MppChannel,
        ];
        let o = offer(vec![
            SettlementModel::MppChannel,
            SettlementModel::MppCharge,
        ]);
        assert_eq!(
            select_model(&o, &all, false).unwrap(),
            SettlementModel::MppCharge
        );
        let channel_only = offer(vec![SettlementModel::MppChannel]);
        let err = select_model(&channel_only, &all, true).unwrap_err();
        assert_eq!(err.code, "no-viable-model");
    }

    #[test]
    fn select_option_takes_the_first_viable_option_in_service_order() {
        let all = [
            SettlementModel::X402,
            SettlementModel::MppCharge,
            SettlementModel::MppChannel,
        ];
        let mut first = offer(vec![SettlementModel::X402]);
        first.pay_to = "GOTHERPAYEE".into();
        let second = offer(vec![SettlementModel::X402]);
        let checks = OfferChecks {
            allowed_payees: Some(vec![PAYEE.into()]),
            ..Default::default()
        };
        let options = [first, second];
        let (picked, model) = select_option(
            &options,
            RESOURCE,
            StellarNetwork::Testnet,
            Some(&checks),
            &all,
            false,
        )
        .unwrap();
        assert_eq!(picked.pay_to, PAYEE);
        assert_eq!(model, SettlementModel::X402);
    }

    #[test]
    fn validate_offer_checks_names_the_bad_field() {
        let checks = OfferChecks {
            max_amount: Some(BTreeMap::from([(ASSET.to_string(), "1.5".to_string())])),
            ..Default::default()
        };
        let message = validate_offer_checks(&checks, StellarNetwork::Testnet).unwrap_err();
        assert!(message.contains("maxAmount"));
    }

    #[test]
    fn mpp_authorization_skips_other_schemes() {
        let got = mpp_authorization(&[(
            "Authorization",
            "Bearer abc, Payment cmVjZWlwdA, Digest def",
        )]);
        assert_eq!(got.as_deref(), Some("Payment cmVjZWlwdA"));
        let none = mpp_authorization(&[("Authorization", "Bearer abc")]);
        assert_eq!(none, None);
    }

    #[test]
    fn header_lookup_is_case_insensitive_and_first_value_wins() {
        let headers = [
            ("payment-required", "first"),
            ("Payment-Required", "second"),
        ];
        assert_eq!(
            header_values(&headers, "PAYMENT-REQUIRED").first().copied(),
            Some("first")
        );
    }

    /// Runs the `headers.json` vectors this module covers. Other vectors need codecs not ported yet.
    #[test]
    fn headers_vectors_for_this_module() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../spec/vectors/headers.json"
        ))
        .unwrap();
        let doc: Value = serde_json::from_str(&text).unwrap();
        for vector in doc["vectors"].as_array().unwrap() {
            match vector["name"].as_str().unwrap() {
                "x402-payment-required-standard-base64" => {
                    let header = vector["expected"]["header"].as_str().unwrap();
                    assert_eq!(
                        decode_payment_required(header).unwrap(),
                        vector["expected"]["decoded"]
                    );
                }
                "x402-payment-required-rejects-invalid-base64" => {
                    let value = vector["input"]["value"].as_str().unwrap();
                    assert!(decode_payment_required(value).is_err());
                }
                _ => {}
            }
        }
    }
}
