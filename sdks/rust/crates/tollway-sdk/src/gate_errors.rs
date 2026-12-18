//! Gate rejection codes, statuses and retry guidance.
//!
//! Mirrors `packages/server/src/gate-errors.ts` and `docs/gate-errors.md`.
//! Every code carries one HTTP status and whether the same payment may be
//! sent again. A client branches on `code`; `reason` is for people.

use serde::{Deserialize, Serialize};

/// The machine-readable code every gate rejection carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GateErrorCode {
    /// The PAYMENT-SIGNATURE header could not be read as an x402 V2 payment.
    PaymentMalformed,
    /// The payment was checked and refused, locally or by the facilitator.
    PaymentInvalid,
    /// This payment already settled for another offer, route or method.
    OfferMismatch,
    /// The same payment is being settled right now by another request.
    SettlementInProgress,
    /// The facilitator refused to settle the payment.
    SettlementFailed,
    /// The facilitator could not be reached, or did not answer `/verify` in time.
    FacilitatorUnavailable,
    /// `/settle` may or may not have landed; the payment is held until it is known.
    SettlementUnknown,
    /// The facilitator answered with something the gate cannot trust.
    FacilitatorInvalidResponse,
    /// The route's dynamic price function failed or returned an invalid price.
    PriceUnavailable,
    /// The gate is missing a handler or is not ready to take payments.
    HandlerNotConfigured,
    /// The router chose a settlement model this gate does not implement.
    ModelNotSupported,
    /// Work failed after the payment was verified, so it was not settled.
    WorkFailed,
    /// Two-phase: the payment was verified but deliberately not settled.
    PaymentNotSettled,
    /// Two-phase: the route outlived the payment's validity window.
    HandlerTimeout,
    /// Two-phase: the route's response was larger than the gate holds.
    ResponseTooLarge,
    /// The body is larger than the route's `bindBody.maxBytes`.
    BodyTooLarge,
    /// The route binds the body and does not accept its content type.
    BodyNotSupported,
    /// The route binds the body, but the adapter did not pass it to the gate.
    BodyNotProvided,
    /// The MPP channel named in TOLLWAY-CHANNEL failed its checks.
    ChannelRefused,
    /// Too many channel registrations or closes; try again after Retry-After.
    ChannelRateLimited,
}

/// What a client may do after a rejection, and what the response carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateErrorSpec {
    /// The HTTP status the gate answers with.
    pub status: u16,
    /// True when sending the identical payment again is safe and may succeed.
    pub retry_same_payment: bool,
    /// Headers this code always carries, lowercase.
    pub headers: &'static [&'static str],
}

impl GateErrorCode {
    /// Every code, in the order the docs list them.
    pub const ALL: &'static [GateErrorCode] = &[
        GateErrorCode::PaymentMalformed,
        GateErrorCode::PaymentInvalid,
        GateErrorCode::OfferMismatch,
        GateErrorCode::SettlementInProgress,
        GateErrorCode::SettlementFailed,
        GateErrorCode::FacilitatorUnavailable,
        GateErrorCode::SettlementUnknown,
        GateErrorCode::FacilitatorInvalidResponse,
        GateErrorCode::PriceUnavailable,
        GateErrorCode::HandlerNotConfigured,
        GateErrorCode::ModelNotSupported,
        GateErrorCode::WorkFailed,
        GateErrorCode::PaymentNotSettled,
        GateErrorCode::HandlerTimeout,
        GateErrorCode::ResponseTooLarge,
        GateErrorCode::BodyTooLarge,
        GateErrorCode::BodyNotSupported,
        GateErrorCode::BodyNotProvided,
        GateErrorCode::ChannelRefused,
        GateErrorCode::ChannelRateLimited,
    ];

    /// Status and retry guidance, as `GATE_ERRORS` in TypeScript.
    pub fn spec(self) -> GateErrorSpec {
        match self {
            GateErrorCode::PaymentMalformed => GateErrorSpec {
                status: 400,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::PaymentInvalid => GateErrorSpec {
                status: 402,
                retry_same_payment: false,
                headers: &["payment-required"],
            },
            GateErrorCode::OfferMismatch => GateErrorSpec {
                status: 409,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::SettlementInProgress => GateErrorSpec {
                status: 409,
                retry_same_payment: true,
                headers: &["retry-after"],
            },
            GateErrorCode::SettlementFailed => GateErrorSpec {
                status: 502,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::FacilitatorUnavailable => GateErrorSpec {
                status: 503,
                retry_same_payment: true,
                headers: &["retry-after"],
            },
            GateErrorCode::SettlementUnknown => GateErrorSpec {
                status: 503,
                retry_same_payment: true,
                headers: &["retry-after"],
            },
            GateErrorCode::FacilitatorInvalidResponse => GateErrorSpec {
                status: 500,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::PriceUnavailable => GateErrorSpec {
                status: 500,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::HandlerNotConfigured => GateErrorSpec {
                status: 500,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::ModelNotSupported => GateErrorSpec {
                status: 501,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::WorkFailed => GateErrorSpec {
                status: 424,
                retry_same_payment: true,
                headers: &[],
            },
            GateErrorCode::PaymentNotSettled => GateErrorSpec {
                status: 503,
                retry_same_payment: true,
                headers: &["retry-after"],
            },
            GateErrorCode::HandlerTimeout => GateErrorSpec {
                status: 504,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::ResponseTooLarge => GateErrorSpec {
                status: 500,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::BodyTooLarge => GateErrorSpec {
                status: 413,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::BodyNotSupported => GateErrorSpec {
                status: 415,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::BodyNotProvided => GateErrorSpec {
                status: 500,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::ChannelRefused => GateErrorSpec {
                status: 402,
                retry_same_payment: false,
                headers: &[],
            },
            GateErrorCode::ChannelRateLimited => GateErrorSpec {
                status: 429,
                retry_same_payment: true,
                headers: &["retry-after"],
            },
        }
    }

    /// Stable wire name, matching `docs/gate-errors.md`.
    pub fn as_str(self) -> &'static str {
        match self {
            GateErrorCode::PaymentMalformed => "payment-malformed",
            GateErrorCode::PaymentInvalid => "payment-invalid",
            GateErrorCode::OfferMismatch => "offer-mismatch",
            GateErrorCode::SettlementInProgress => "settlement-in-progress",
            GateErrorCode::SettlementFailed => "settlement-failed",
            GateErrorCode::FacilitatorUnavailable => "facilitator-unavailable",
            GateErrorCode::SettlementUnknown => "settlement-unknown",
            GateErrorCode::FacilitatorInvalidResponse => "facilitator-invalid-response",
            GateErrorCode::PriceUnavailable => "price-unavailable",
            GateErrorCode::HandlerNotConfigured => "handler-not-configured",
            GateErrorCode::ModelNotSupported => "model-not-supported",
            GateErrorCode::WorkFailed => "work-failed",
            GateErrorCode::PaymentNotSettled => "payment-not-settled",
            GateErrorCode::HandlerTimeout => "handler-timeout",
            GateErrorCode::ResponseTooLarge => "response-too-large",
            GateErrorCode::BodyTooLarge => "body-too-large",
            GateErrorCode::BodyNotSupported => "body-not-supported",
            GateErrorCode::BodyNotProvided => "body-not-provided",
            GateErrorCode::ChannelRefused => "channel-refused",
            GateErrorCode::ChannelRateLimited => "channel-rate-limited",
        }
    }
}

/// A rejection as the gate returns it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateRejection {
    pub code: GateErrorCode,
    /// A message for people. Never branch on it.
    pub reason: String,
    /// The facilitator's own reason, when there is one. Never used as `code`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_reason: Option<String>,
    /// Extra headers such as `retry-after`, beyond the code's fixed set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra_headers: Vec<(String, String)>,
}

/// The JSON body every adapter sends for a rejection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateErrorBody {
    pub error: GateErrorDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateErrorDetail {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_reason: Option<String>,
}

/// A rejection ready to send: one status, one set of headers, one body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedGateRejection {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: GateErrorBody,
}

impl GateRejection {
    /// Builds a rejection whose status comes from [`GateErrorCode::spec`].
    pub fn new(code: GateErrorCode, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
            upstream_reason: None,
            extra_headers: Vec::new(),
        }
    }

    pub fn with_upstream_reason(mut self, reason: impl Into<String>) -> Self {
        self.upstream_reason = Some(reason.into());
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.extra_headers.push((name.into(), value.into()));
        self
    }

    /// Turns a rejection into the response every adapter sends.
    pub fn render(&self) -> RenderedGateRejection {
        let mut headers = Vec::new();
        for name in self.code.spec().headers {
            match *name {
                "retry-after" => headers.push(("retry-after".into(), "1".into())),
                "payment-required" => headers.push(("payment-required".into(), "1".into())),
                other => headers.push((other.into(), "1".into())),
            }
        }
        headers.extend(self.extra_headers.iter().cloned());
        RenderedGateRejection {
            status: self.code.spec().status,
            headers,
            body: GateErrorBody {
                error: GateErrorDetail {
                    code: self.code.as_str().into(),
                    message: self.reason.clone(),
                    upstream_reason: self.upstream_reason.clone(),
                },
            },
        }
    }
}

/// A `Retry-After` value in whole seconds, at least one.
pub fn retry_after_seconds(ms: u64) -> u64 {
    ms.div_ceil(1000).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_renders_with_its_status() {
        for code in GateErrorCode::ALL {
            let rendered = GateRejection::new(*code, "x").render();
            assert_eq!(rendered.status, code.spec().status);
            assert_eq!(rendered.body.error.code, code.as_str());
        }
    }

    #[test]
    fn retry_after_is_at_least_one_second() {
        assert_eq!(retry_after_seconds(0), 1);
        assert_eq!(retry_after_seconds(1), 1);
        assert_eq!(retry_after_seconds(1000), 1);
        assert_eq!(retry_after_seconds(1001), 2);
    }
}
