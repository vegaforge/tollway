package tollway

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"math/big"
	"os"
	"regexp"
	"sort"
	"strconv"
	"strings"
	"time"
	_ "time/tzdata"
)

const PolicyVersion = 1

const maxSafeInteger int64 = 9007199254740991

type PolicyMode string

const (
	PolicyModeEnforce PolicyMode = "enforce"
	PolicyModeDryRun  PolicyMode = "dry-run"
)

type WeekStartsOn string

const (
	WeekStartsMonday WeekStartsOn = "monday"
	WeekStartsSunday WeekStartsOn = "sunday"
)

type ResourceMatch string

const (
	ResourceMatchExact  ResourceMatch = "exact"
	ResourceMatchPrefix ResourceMatch = "prefix"
)

type RateLimitCount string

const (
	RateLimitCountSettlements RateLimitCount = "settlements"
	RateLimitCountAttempts    RateLimitCount = "attempts"
)

type RateLimitScope string

const (
	RateLimitScopeGlobal          RateLimitScope = "global"
	RateLimitScopePerCounterparty RateLimitScope = "per-counterparty"
)

type AnomalyScope string

const (
	AnomalyScopeAsset      AnomalyScope = "asset"
	AnomalyScopeAssetPayee AnomalyScope = "asset-payee"
)

type AdaptiveAnomalyKind string

const AdaptiveAnomalyKindEWMA AdaptiveAnomalyKind = "ewma"

type Policy struct {
	Schema        *string                     `json:"$schema,omitempty"`
	PolicyVersion int                         `json:"policyVersion"`
	Mode          *PolicyMode                 `json:"mode,omitempty"`
	Budgets       *Budgets                    `json:"budgets,omitempty"`
	PerService    map[string]PerServiceEntry  `json:"perService,omitempty"`
	PerResource   map[string]PerResourceEntry `json:"perResource,omitempty"`
	PerModel      map[string]PerModelEntry    `json:"perModel,omitempty"`
	RateLimit     *RateLimit                  `json:"rateLimit,omitempty"`
	Anomaly       *Anomaly                    `json:"anomaly,omitempty"`
}

type Budgets struct {
	Daily                *string       `json:"daily,omitempty"`
	Weekly               *string       `json:"weekly,omitempty"`
	Monthly              *string       `json:"monthly,omitempty"`
	Rolling              *WindowCap    `json:"rolling,omitempty"`
	WarningThresholdsBps []int         `json:"warningThresholdsBps,omitempty"`
	Timezone             *string       `json:"timezone,omitempty"`
	WeekStartsOn         *WeekStartsOn `json:"weekStartsOn,omitempty"`
	Total                *string       `json:"total,omitempty"`
}

type WindowCap struct {
	WindowSeconds int    `json:"windowSeconds"`
	Cap           string `json:"cap"`
}

type PerServiceEntry struct {
	Cap                  *string    `json:"cap,omitempty"`
	DailyCap             *string    `json:"dailyCap,omitempty"`
	Window               *WindowCap `json:"window,omitempty"`
	WarningThresholdsBps []int      `json:"warningThresholdsBps,omitempty"`
}

type PerResourceEntry struct {
	Cap      *string        `json:"cap,omitempty"`
	DailyCap *string        `json:"dailyCap,omitempty"`
	Window   *WindowCap     `json:"window,omitempty"`
	Match    *ResourceMatch `json:"match,omitempty"`
}

type PerModelEntry struct {
	Enabled           *bool   `json:"enabled,omitempty"`
	MinChannelDeposit *string `json:"minChannelDeposit,omitempty"`
}

type RateLimit struct {
	RequestsPerMinute       *int              `json:"requestsPerMinute,omitempty"`
	Windows                 []RateLimitWindow `json:"windows,omitempty"`
	Count                   *RateLimitCount   `json:"count,omitempty"`
	Scope                   *RateLimitScope   `json:"scope,omitempty"`
	PerCounterpartyKeyLimit *int              `json:"perCounterpartyKeyLimit,omitempty"`
}

type RateLimitWindow struct {
	WindowSeconds int `json:"windowSeconds"`
	Limit         int `json:"limit"`
}

type Anomaly struct {
	MaxSpendPerMinute *string          `json:"maxSpendPerMinute,omitempty"`
	Adaptive          *AdaptiveAnomaly `json:"adaptive,omitempty"`
}

type AdaptiveAnomaly struct {
	Kind                       AdaptiveAnomalyKind `json:"kind"`
	Smoothing                  Rational            `json:"smoothing"`
	Sensitivity                Rational            `json:"sensitivity"`
	WarmupPeriods              int                 `json:"warmupPeriods"`
	Scope                      *AnomalyScope       `json:"scope,omitempty"`
	MaxBaselineGrowthPerMinute *string             `json:"maxBaselineGrowthPerMinute,omitempty"`
}

type Rational struct {
	Numerator   string `json:"numerator"`
	Denominator string `json:"denominator"`
}

type PolicyIssue struct {
	Path    string
	Message string
}

type PolicyLoadErrorKind string

const (
	PolicyLoadErrorRead       PolicyLoadErrorKind = "read"
	PolicyLoadErrorJSON       PolicyLoadErrorKind = "json"
	PolicyLoadErrorValidation PolicyLoadErrorKind = "validation"
)

type PolicyLoadError struct {
	Kind     PolicyLoadErrorKind
	FilePath string
	Issues   []PolicyIssue
	Message  string
	Cause    error
}

func (e *PolicyLoadError) Error() string { return e.Message }

func (e *PolicyLoadError) Unwrap() error { return e.Cause }

var (
	integerStringPattern         = regexp.MustCompile(`^[0-9]+$`)
	positiveIntegerStringPattern = regexp.MustCompile(`^[1-9][0-9]*$`)
)

func policyPath(base, segment string) string {
	if base == "" {
		return segment
	}
	return base + "." + segment
}

func formatPolicyIssues(issues []PolicyIssue) string {
	lines := make([]string, 0, len(issues))
	for _, issue := range issues {
		path := issue.Path
		if path == "" {
			path = "(root)"
		}
		lines = append(lines, fmt.Sprintf("%s: %s", path, issue.Message))
	}
	return strings.Join(lines, "\n")
}

func newPolicyLoadError(kind PolicyLoadErrorKind, filePath, message string, issues []PolicyIssue, cause error) *PolicyLoadError {
	var engineCause error
	if cause != nil {
		engineCause = WrapError(ErrInvalidPolicy, message, cause)
	} else {
		engineCause = NewError(ErrInvalidPolicy, message)
	}
	return &PolicyLoadError{
		Kind:     kind,
		FilePath: filePath,
		Issues:   issues,
		Message:  message,
		Cause:    engineCause,
	}
}

func ParsePolicy(data []byte) (*Policy, error) {
	document, err := decodePolicyJSON(data)
	if err != nil {
		message := fmt.Sprintf("policy document is not valid JSON: %v", err)
		return nil, newPolicyLoadError(PolicyLoadErrorJSON, "", message, nil, err)
	}
	return parsePolicyDocument(document, "")
}

func ParsePolicyDocument(document any) (*Policy, error) {
	return parsePolicyDocument(document, "")
}

func parsePolicyDocument(document any, filePath string) (*Policy, error) {
	migrated, issues := migratePolicyDocument(document)
	if len(issues) > 0 {
		return nil, validationLoadError(filePath, issues)
	}
	validator := &policyValidator{}
	validator.validateRoot(migrated)
	if len(validator.issues) > 0 {
		return nil, validationLoadError(filePath, validator.issues)
	}
	normalized := normalizePolicyNumbers(migrated)
	encoded, err := json.Marshal(normalized)
	if err != nil {
		return nil, newPolicyLoadError(PolicyLoadErrorValidation, filePath, fmt.Sprintf("invalid policy: %v", err), nil, err)
	}
	var policy Policy
	if err := json.Unmarshal(encoded, &policy); err != nil {
		return nil, newPolicyLoadError(PolicyLoadErrorValidation, filePath, fmt.Sprintf("invalid policy: %v", err), nil, err)
	}
	return &policy, nil
}

func validationLoadError(filePath string, issues []PolicyIssue) *PolicyLoadError {
	var message string
	if filePath == "" {
		message = "invalid policy:\n" + formatPolicyIssues(issues)
	} else {
		message = fmt.Sprintf("invalid policy in %s:\n%s", filePath, formatPolicyIssues(issues))
	}
	return newPolicyLoadError(PolicyLoadErrorValidation, filePath, message, issues, nil)
}

func LoadPolicyFile(filePath string) (*Policy, error) {
	data, err := os.ReadFile(filePath)
	if err != nil {
		message := fmt.Sprintf("cannot read policy file %s: %v", filePath, err)
		return nil, newPolicyLoadError(PolicyLoadErrorRead, filePath, message, nil, err)
	}
	document, err := decodePolicyJSON(data)
	if err != nil {
		message := fmt.Sprintf("%s is not valid JSON: %v", filePath, err)
		return nil, newPolicyLoadError(PolicyLoadErrorJSON, filePath, message, nil, err)
	}
	return parsePolicyDocument(document, filePath)
}

func decodePolicyJSON(data []byte) (any, error) {
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.UseNumber()
	var document any
	if err := decoder.Decode(&document); err != nil {
		return nil, err
	}
	var trailing any
	if err := decoder.Decode(&trailing); err != io.EOF {
		if err == nil {
			return nil, fmt.Errorf("unexpected trailing JSON value")
		}
		return nil, err
	}
	return document, nil
}

func migratePolicyDocument(document any) (map[string]any, []PolicyIssue) {
	object, ok := document.(map[string]any)
	if !ok {
		return nil, []PolicyIssue{{Path: "", Message: "expected object"}}
	}
	migrated := make(map[string]any, len(object)+1)
	for key, value := range object {
		migrated[key] = value
	}
	version, exists := migrated["policyVersion"]
	if !exists {
		migrated["policyVersion"] = int64(PolicyVersion)
		return migrated, nil
	}
	if n, ok := policyVersionInteger(version); ok {
		if n == 0 {
			migrated["policyVersion"] = int64(PolicyVersion)
			return migrated, nil
		}
		if n == 1 {
			return migrated, nil
		}
		return nil, []PolicyIssue{{
			Path:    "policyVersion",
			Message: fmt.Sprintf("unsupported policy version %d; supported versions are 0 (legacy) and 1", n),
		}}
	}
	return nil, []PolicyIssue{{
		Path:    "policyVersion",
		Message: fmt.Sprintf("unsupported policy version %s; supported versions are 0 (legacy) and 1", formatPolicyValue(version)),
	}}
}

func policyVersionInteger(value any) (int64, bool) {
	number, ok := integerValue(value)
	if !ok {
		return 0, false
	}
	return number, true
}

func formatPolicyValue(value any) string {
	if value == nil {
		return "null"
	}
	switch v := value.(type) {
	case string:
		return v
	case bool:
		return strconv.FormatBool(v)
	case json.Number:
		return v.String()
	default:
		return fmt.Sprint(v)
	}
}

func integerValue(value any) (int64, bool) {
	switch v := value.(type) {
	case json.Number:
		rat, ok := new(big.Rat).SetString(v.String())
		if !ok || !rat.IsInt() || !rat.Num().IsInt64() {
			return 0, false
		}
		return rat.Num().Int64(), true
	case float64:
		if v != v || v > float64(maxSafeInteger) || v < float64(-maxSafeInteger) || v != float64(int64(v)) {
			return 0, false
		}
		return int64(v), true
	case int:
		return int64(v), true
	case int8:
		return int64(v), true
	case int16:
		return int64(v), true
	case int32:
		return int64(v), true
	case int64:
		return v, true
	case uint:
		if uint64(v) > uint64(maxSafeInteger) {
			return 0, false
		}
		return int64(v), true
	case uint8:
		return int64(v), true
	case uint16:
		return int64(v), true
	case uint32:
		return int64(v), true
	case uint64:
		if v > uint64(maxSafeInteger) {
			return 0, false
		}
		return int64(v), true
	default:
		return 0, false
	}
}

func normalizePolicyNumbers(value any) any {
	switch v := value.(type) {
	case map[string]any:
		out := make(map[string]any, len(v))
		for key, item := range v {
			out[key] = normalizePolicyNumbers(item)
		}
		return out
	case []any:
		out := make([]any, len(v))
		for i, item := range v {
			out[i] = normalizePolicyNumbers(item)
		}
		return out
	case json.Number:
		if n, ok := integerValue(v); ok {
			return n
		}
		return v
	case float64:
		if n, ok := integerValue(v); ok {
			return n
		}
		return v
	default:
		return value
	}
}

type policyValidator struct {
	issues []PolicyIssue
}

func (v *policyValidator) add(path, message string) {
	v.issues = append(v.issues, PolicyIssue{Path: path, Message: message})
}

func sortedMapKeys(m map[string]any) []string {
	keys := make([]string, 0, len(m))
	for key := range m {
		keys = append(keys, key)
	}
	sort.Strings(keys)
	return keys
}

func (v *policyValidator) checkUnknown(object map[string]any, base string, allowed map[string]bool) {
	for _, key := range sortedMapKeys(object) {
		if !allowed[key] {
			v.add(policyPath(base, key), "unrecognized key")
		}
	}
}

func (v *policyValidator) validateRoot(root map[string]any) {
	v.checkUnknown(root, "", map[string]bool{
		"$schema": true, "policyVersion": true, "mode": true, "budgets": true,
		"perService": true, "perResource": true, "perModel": true,
		"rateLimit": true, "anomaly": true,
	})
	if value, ok := root["$schema"]; ok {
		if _, ok := value.(string); !ok {
			v.add("$schema", "expected string")
		}
	}
	if value, ok := root["policyVersion"]; ok {
		if n, ok := integerValue(value); !ok || n != PolicyVersion {
			v.add("policyVersion", "expected 1")
		}
	}
	if value, ok := root["mode"]; ok {
		s, ok := value.(string)
		if !ok || (s != string(PolicyModeEnforce) && s != string(PolicyModeDryRun)) {
			v.add("mode", "expected 'enforce' or 'dry-run'")
		}
	}
	v.validateBudgets(root)
	v.validatePerService(root)
	v.validatePerResource(root)
	v.validatePerModel(root)
	v.validateRateLimit(root)
	v.validateAnomaly(root)
}

func (v *policyValidator) validateBudgets(root map[string]any) {
	value, exists := root["budgets"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("budgets", "expected object")
		return
	}
	v.checkUnknown(object, "budgets", map[string]bool{
		"daily": true, "weekly": true, "monthly": true, "rolling": true,
		"warningThresholdsBps": true, "timezone": true, "weekStartsOn": true, "total": true,
	})
	for _, key := range []string{"daily", "weekly", "monthly", "total"} {
		if item, ok := object[key]; ok {
			v.validateIntegerString(item, policyPath("budgets", key))
		}
	}
	if item, ok := object["rolling"]; ok {
		v.validateWindowCap(item, policyPath("budgets", "rolling"))
	}
	if item, ok := object["warningThresholdsBps"]; ok {
		v.validateWarningThresholds(item, policyPath("budgets", "warningThresholdsBps"))
	}
	if item, ok := object["timezone"]; ok {
		s, ok := item.(string)
		if !ok || !isValidTimeZone(s) {
			v.add(policyPath("budgets", "timezone"), "expected a valid IANA time zone")
		}
	}
	if item, ok := object["weekStartsOn"]; ok {
		s, ok := item.(string)
		if !ok || (s != string(WeekStartsMonday) && s != string(WeekStartsSunday)) {
			v.add(policyPath("budgets", "weekStartsOn"), "expected 'monday' or 'sunday'")
		}
	}
}

func (v *policyValidator) validateWindowCap(value any, base string) {
	object, ok := value.(map[string]any)
	if !ok {
		v.add(base, "expected object")
		return
	}
	v.checkUnknown(object, base, map[string]bool{"windowSeconds": true, "cap": true})
	if item, ok := object["windowSeconds"]; ok {
		v.validateIntegerRange(item, policyPath(base, "windowSeconds"), 1)
	} else {
		v.add(policyPath(base, "windowSeconds"), "expected integer >= 1")
	}
	if item, ok := object["cap"]; ok {
		v.validateIntegerString(item, policyPath(base, "cap"))
	} else {
		v.add(policyPath(base, "cap"), "expected integer string")
	}
}

func (v *policyValidator) validateWarningThresholds(value any, base string) {
	array, ok := value.([]any)
	if !ok || len(array) < 1 {
		v.add(base, "expected non-empty array of basis points")
		return
	}
	seen := make(map[int64]bool, len(array))
	for index, item := range array {
		path := policyPath(base, strconv.Itoa(index))
		number, ok := integerValue(item)
		if !ok || number < 1 || number > 10000 || number > maxSafeInteger {
			v.add(path, "expected integer 1..10000")
			continue
		}
		if seen[number] {
			v.add(base, "warning thresholds must be unique")
		} else {
			seen[number] = true
		}
	}
}

func (v *policyValidator) validateIntegerString(value any, path string) {
	s, ok := value.(string)
	if !ok || !integerStringPattern.MatchString(s) {
		v.add(path, "expected an integer string in the asset's smallest unit")
	}
}

func (v *policyValidator) validatePositiveIntegerString(value any, path string) {
	s, ok := value.(string)
	if !ok || !positiveIntegerStringPattern.MatchString(s) {
		v.add(path, "expected a positive integer string")
	}
}

func (v *policyValidator) validateIntegerRange(value any, path string, minimum int64) {
	number, ok := integerValue(value)
	if !ok {
		v.add(path, "expected integer")
		return
	}
	if number < minimum {
		v.add(path, fmt.Sprintf("Too small: expected number to be >="+strconv.FormatInt(minimum, 10)))
		return
	}
	if number > maxSafeInteger {
		v.add(path, "Too big: expected number to be <=9007199254740991")
	}
}

func (v *policyValidator) validatePerService(root map[string]any) {
	value, exists := root["perService"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("perService", "expected object")
		return
	}
	allowed := map[string]bool{
		"cap": true, "dailyCap": true, "window": true, "warningThresholdsBps": true,
	}
	for _, key := range sortedMapKeys(object) {
		path := policyPath("perService", key)
		if key == "" {
			v.add(path, "key must be non-empty")
			continue
		}
		entry, ok := object[key].(map[string]any)
		if !ok {
			v.add(path, "expected object")
			continue
		}
		v.checkUnknown(entry, path, allowed)
		if item, ok := entry["cap"]; ok {
			v.validateIntegerString(item, policyPath(path, "cap"))
		}
		if item, ok := entry["dailyCap"]; ok {
			v.validateIntegerString(item, policyPath(path, "dailyCap"))
		}
		if item, ok := entry["window"]; ok {
			v.validateWindowCap(item, policyPath(path, "window"))
		}
		if item, ok := entry["warningThresholdsBps"]; ok {
			v.validateWarningThresholds(item, policyPath(path, "warningThresholdsBps"))
		}
	}
}

func (v *policyValidator) validatePerResource(root map[string]any) {
	value, exists := root["perResource"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("perResource", "expected object")
		return
	}
	allowed := map[string]bool{"cap": true, "dailyCap": true, "window": true, "match": true}
	for _, key := range sortedMapKeys(object) {
		path := policyPath("perResource", key)
		if key == "" {
			v.add(path, "key must be non-empty")
			continue
		}
		entry, ok := object[key].(map[string]any)
		if !ok {
			v.add(path, "expected object")
			continue
		}
		v.checkUnknown(entry, path, allowed)
		if item, ok := entry["cap"]; ok {
			v.validateIntegerString(item, policyPath(path, "cap"))
		}
		if item, ok := entry["dailyCap"]; ok {
			v.validateIntegerString(item, policyPath(path, "dailyCap"))
		}
		if item, ok := entry["window"]; ok {
			v.validateWindowCap(item, policyPath(path, "window"))
		}
		if item, ok := entry["match"]; ok {
			s, ok := item.(string)
			if !ok || (s != string(ResourceMatchExact) && s != string(ResourceMatchPrefix)) {
				v.add(policyPath(path, "match"), "expected 'exact' or 'prefix'")
			}
		}
	}
}

func (v *policyValidator) validatePerModel(root map[string]any) {
	value, exists := root["perModel"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("perModel", "expected object")
		return
	}
	allowed := map[string]bool{"enabled": true, "minChannelDeposit": true}
	for _, model := range sortedMapKeys(object) {
		path := policyPath("perModel", model)
		if model != string(ModelX402) && model != string(ModelMPPCharge) && model != string(ModelMPPChannel) {
			v.add(path, "unrecognized model")
			continue
		}
		entry, ok := object[model].(map[string]any)
		if !ok {
			v.add(path, "expected object")
			continue
		}
		v.checkUnknown(entry, path, allowed)
		if item, ok := entry["enabled"]; ok {
			if _, ok := item.(bool); !ok {
				v.add(policyPath(path, "enabled"), "expected boolean")
			}
		}
		if item, ok := entry["minChannelDeposit"]; ok {
			v.validateIntegerString(item, policyPath(path, "minChannelDeposit"))
		}
	}
}

func (v *policyValidator) validateRateLimit(root map[string]any) {
	value, exists := root["rateLimit"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("rateLimit", "expected object")
		return
	}
	v.checkUnknown(object, "rateLimit", map[string]bool{
		"requestsPerMinute": true, "windows": true, "count": true,
		"scope": true, "perCounterpartyKeyLimit": true,
	})
	_, hasRequests := object["requestsPerMinute"]
	_, hasWindows := object["windows"]
	if hasRequests && hasWindows {
		v.add("rateLimit.windows", "set either requestsPerMinute or windows, not both")
	}
	if item, ok := object["requestsPerMinute"]; ok {
		v.validateIntegerRange(item, "rateLimit.requestsPerMinute", 0)
	}
	if item, ok := object["windows"]; ok {
		array, ok := item.([]any)
		if !ok || len(array) < 1 {
			v.add("rateLimit.windows", "expected non-empty array")
		} else {
			for index, window := range array {
				base := policyPath("rateLimit.windows", strconv.Itoa(index))
				entry, ok := window.(map[string]any)
				if !ok {
					v.add(base, "expected object")
					continue
				}
				v.checkUnknown(entry, base, map[string]bool{"windowSeconds": true, "limit": true})
				if ws, ok := entry["windowSeconds"]; ok {
					v.validateIntegerRange(ws, policyPath(base, "windowSeconds"), 1)
				} else {
					v.add(policyPath(base, "windowSeconds"), "expected integer >= 1")
				}
				if limit, ok := entry["limit"]; ok {
					v.validateIntegerRange(limit, policyPath(base, "limit"), 0)
				} else {
					v.add(policyPath(base, "limit"), "expected non-negative integer")
				}
			}
		}
	}
	if item, ok := object["count"]; ok {
		s, ok := item.(string)
		if !ok || (s != string(RateLimitCountSettlements) && s != string(RateLimitCountAttempts)) {
			v.add("rateLimit.count", "expected 'settlements' or 'attempts'")
		}
	}
	if item, ok := object["scope"]; ok {
		s, ok := item.(string)
		if !ok || (s != string(RateLimitScopeGlobal) && s != string(RateLimitScopePerCounterparty)) {
			v.add("rateLimit.scope", "expected 'global' or 'per-counterparty'")
		}
	}
	if item, ok := object["perCounterpartyKeyLimit"]; ok {
		v.validateIntegerRange(item, "rateLimit.perCounterpartyKeyLimit", 1)
	}
}

func (v *policyValidator) validateAnomaly(root map[string]any) {
	value, exists := root["anomaly"]
	if !exists {
		return
	}
	object, ok := value.(map[string]any)
	if !ok {
		v.add("anomaly", "expected object")
		return
	}
	v.checkUnknown(object, "anomaly", map[string]bool{"maxSpendPerMinute": true, "adaptive": true})
	if item, ok := object["maxSpendPerMinute"]; ok {
		v.validateIntegerString(item, "anomaly.maxSpendPerMinute")
	}
	if item, ok := object["adaptive"]; ok {
		v.validateAdaptiveAnomaly(item, "anomaly.adaptive")
	}
}

var adaptiveRationalAttributes = map[string]bool{"numerator": true, "denominator": true}

func (v *policyValidator) validateAdaptiveAnomaly(value any, base string) {
	object, ok := value.(map[string]any)
	if !ok {
		v.add(base, "expected object")
		return
	}
	v.checkUnknown(object, base, map[string]bool{
		"kind": true, "smoothing": true, "sensitivity": true, "warmupPeriods": true,
		"scope": true, "maxBaselineGrowthPerMinute": true,
	})
	if kind, ok := object["kind"]; ok {
		s, ok := kind.(string)
		if !ok || s != string(AdaptiveAnomalyKindEWMA) {
			v.add(policyPath(base, "kind"), "expected 'ewma'")
		}
	} else {
		v.add(policyPath(base, "kind"), "expected 'ewma'")
	}
	var smoothingNumerator, smoothingDenominator *big.Int
	if item, ok := object["smoothing"]; ok {
		smoothingNumerator, smoothingDenominator = v.validateRational(item, policyPath(base, "smoothing"))
	} else {
		v.add(policyPath(base, "smoothing"), "expected object")
	}
	if smoothingNumerator != nil && smoothingDenominator != nil && smoothingNumerator.Cmp(smoothingDenominator) > 0 {
		v.add(policyPath(base, "smoothing"), "smoothing must be no greater than one")
	}
	if item, ok := object["sensitivity"]; ok {
		v.validateRational(item, policyPath(base, "sensitivity"))
	} else {
		v.add(policyPath(base, "sensitivity"), "expected object")
	}
	if item, ok := object["warmupPeriods"]; ok {
		v.validateIntegerRange(item, policyPath(base, "warmupPeriods"), 1)
	} else {
		v.add(policyPath(base, "warmupPeriods"), "expected positive integer")
	}
	if item, ok := object["scope"]; ok {
		s, ok := item.(string)
		if !ok || (s != string(AnomalyScopeAsset) && s != string(AnomalyScopeAssetPayee)) {
			v.add(policyPath(base, "scope"), "expected 'asset' or 'asset-payee'")
		}
	}
	if item, ok := object["maxBaselineGrowthPerMinute"]; ok {
		v.validateIntegerString(item, policyPath(base, "maxBaselineGrowthPerMinute"))
	}
}

func (v *policyValidator) validateRational(value any, base string) (*big.Int, *big.Int) {
	object, ok := value.(map[string]any)
	if !ok {
		v.add(base, "expected object")
		return nil, nil
	}
	v.checkUnknown(object, base, adaptiveRationalAttributes)
	var numerator, denominator *big.Int
	if item, ok := object["numerator"]; ok {
		numerator = v.parsePositiveIntegerString(item, policyPath(base, "numerator"))
	} else {
		v.add(policyPath(base, "numerator"), "expected positive integer string")
	}
	if item, ok := object["denominator"]; ok {
		denominator = v.parsePositiveIntegerString(item, policyPath(base, "denominator"))
	} else {
		v.add(policyPath(base, "denominator"), "expected positive integer string")
	}
	return numerator, denominator
}

func (v *policyValidator) parsePositiveIntegerString(value any, path string) *big.Int {
	s, ok := value.(string)
	if !ok || !positiveIntegerStringPattern.MatchString(s) {
		v.add(path, "expected positive integer string")
		return nil
	}
	number, ok := new(big.Int).SetString(s, 10)
	if !ok {
		v.add(path, "expected positive integer string")
		return nil
	}
	return number
}

func isValidTimeZone(name string) bool {
	if name == "" || strings.TrimSpace(name) != name || name == "Local" {
		return false
	}
	_, err := time.LoadLocation(name)
	return err == nil
}
