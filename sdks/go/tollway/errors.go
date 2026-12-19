package tollway

import "fmt"

// ErrorCode is a stable public error code shared across SDKs.
type ErrorCode string

const (
	ErrNotImplemented            ErrorCode = "not-implemented"
	ErrNoViableModel             ErrorCode = "no-viable-model"
	ErrInvalidReceipt            ErrorCode = "invalid-receipt"
	ErrInvalidSigningKey         ErrorCode = "invalid-signing-key"
	ErrSignerFailed              ErrorCode = "signer-failed"
	ErrBodyTooLarge              ErrorCode = "body-too-large"
	ErrInvalidAmount             ErrorCode = "invalid-amount"
	ErrInvalidQuote              ErrorCode = "invalid-quote"
	ErrInvalidDiscovery          ErrorCode = "invalid-discovery"
	ErrInvalidPolicy             ErrorCode = "invalid-policy"
	ErrCanonicalizationFailed    ErrorCode = "canonicalization-failed"
	ErrInvalidSignatureEncoding  ErrorCode = "invalid-signature-encoding"
	ErrInvalidKeySet             ErrorCode = "invalid-key-set"
	ErrKeySetUnavailable         ErrorCode = "key-set-unavailable"
	ErrBudgetExceeded            ErrorCode = "budget-exceeded"
	ErrPaymentFailed             ErrorCode = "payment-failed"
	ErrOutcomeUnknown            ErrorCode = "outcome-unknown"
	ErrFacilitatorUnsupported    ErrorCode = "facilitator-unsupported"
	ErrFacilitatorUnavailable    ErrorCode = "facilitator-unavailable"
	ErrFacilitatorInvalidResp    ErrorCode = "facilitator-invalid-response"
	ErrPolicyBlocked             ErrorCode = "policy-blocked"
	ErrOfferRejected             ErrorCode = "offer-rejected"
	ErrReceiptVerificationFailed ErrorCode = "receipt-verification-failed"
	ErrReceiptOfferMismatch      ErrorCode = "receipt-offer-mismatch"
	ErrOfferNetworkMismatch      ErrorCode = "offer-network-mismatch"
	ErrChannelNotFound           ErrorCode = "channel-not-found"
	ErrChannelNotOpen            ErrorCode = "channel-not-open"
	ErrChannelAlreadyClosed      ErrorCode = "channel-already-closed"
	ErrCommitmentConflict        ErrorCode = "commitment-conflict"
	ErrPolicyReservation         ErrorCode = "policy-reservation"
	ErrChannelPoolExhausted      ErrorCode = "channel-pool-exhausted"
	ErrInvalidStoreConfig        ErrorCode = "invalid-store-config"
	ErrCorruptChannelRecord      ErrorCode = "corrupt-channel-record"
	ErrCommitmentExceedsDeposit  ErrorCode = "commitment-exceeds-deposit"
	ErrSettlementMismatch        ErrorCode = "settlement-mismatch"
	ErrRecoveryNotEffective      ErrorCode = "recovery-not-effective"
	ErrCounterpartyQuarantined   ErrorCode = "counterparty-quarantined"
	ErrChannelOpenFailed         ErrorCode = "channel-open-failed"
	ErrInvalidMetricsQuery       ErrorCode = "invalid-metrics-query"
	ErrInvalidMetric             ErrorCode = "invalid-metric"
	ErrMetricsQueryTooLarge      ErrorCode = "metrics-query-too-large"
	ErrInvalidReceiptQuery       ErrorCode = "invalid-receipt-query"
	ErrInvalidCursor             ErrorCode = "invalid-cursor"
	ErrCorruptReceipt            ErrorCode = "corrupt-receipt"
	ErrReceiptConflict           ErrorCode = "receipt-conflict"
	ErrApprovalTimeout           ErrorCode = "approval-timeout"
	ErrApprovalDenied            ErrorCode = "approval-denied"
	ErrReceiptLogConflict        ErrorCode = "receipt-log-conflict"
	ErrCorruptReceiptLog         ErrorCode = "corrupt-receipt-log"
)

var AllErrorCodes = []ErrorCode{
	ErrNotImplemented, ErrNoViableModel, ErrInvalidReceipt, ErrInvalidSigningKey, ErrSignerFailed,
	ErrBodyTooLarge, ErrInvalidAmount, ErrInvalidQuote, ErrInvalidDiscovery, ErrInvalidPolicy,
	ErrCanonicalizationFailed, ErrInvalidSignatureEncoding, ErrInvalidKeySet, ErrKeySetUnavailable,
	ErrBudgetExceeded, ErrPaymentFailed, ErrOutcomeUnknown, ErrFacilitatorUnsupported, ErrFacilitatorUnavailable,
	ErrFacilitatorInvalidResp, ErrPolicyBlocked, ErrOfferRejected, ErrReceiptVerificationFailed,
	ErrReceiptOfferMismatch, ErrOfferNetworkMismatch, ErrChannelNotFound, ErrChannelNotOpen,
	ErrChannelAlreadyClosed, ErrCommitmentConflict, ErrPolicyReservation, ErrChannelPoolExhausted,
	ErrInvalidStoreConfig, ErrCorruptChannelRecord, ErrCommitmentExceedsDeposit, ErrSettlementMismatch,
	ErrRecoveryNotEffective, ErrCounterpartyQuarantined, ErrChannelOpenFailed, ErrInvalidMetricsQuery,
	ErrInvalidMetric, ErrMetricsQueryTooLarge, ErrInvalidReceiptQuery, ErrInvalidCursor, ErrCorruptReceipt,
	ErrReceiptConflict, ErrApprovalTimeout, ErrApprovalDenied, ErrReceiptLogConflict, ErrCorruptReceiptLog,
}

// TollwayError is a typed error with a stable code.
type TollwayError struct {
	Code    ErrorCode
	Message string
	Cause   error
}

func (e *TollwayError) Error() string {
	if e.Cause != nil {
		return fmt.Sprintf("%s: %s: %v", e.Code, e.Message, e.Cause)
	}
	return fmt.Sprintf("%s: %s", e.Code, e.Message)
}

func (e *TollwayError) Unwrap() error { return e.Cause }

func NewError(code ErrorCode, message string) *TollwayError {
	return &TollwayError{Code: code, Message: message}
}

// NewTollwayError is an alias for NewError for compatibility with early drafts.
func NewTollwayError(code ErrorCode, message string) *TollwayError {
	return NewError(code, message)
}

func WrapError(code ErrorCode, message string, cause error) *TollwayError {
	return &TollwayError{Code: code, Message: message, Cause: cause}
}
