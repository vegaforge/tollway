package tollway

import (
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/santhosh-tekuri/jsonschema/v6"
)

type policyVectorFile struct {
	Vectors []struct {
		Name   string `json:"name"`
		Policy any    `json:"policy"`
		Error  *struct {
			Code         string `json:"code"`
			ExpectedPath string `json:"expectedPath"`
			Issues       []struct {
				Path    []string `json:"path"`
				Message string   `json:"message"`
			} `json:"issues"`
		} `json:"error"`
	} `json:"vectors"`
}

func unmarshalVectorJSON(data []byte, target any) error {
	return json.Unmarshal(data, target)
}

func loadPolicyVectors(t *testing.T) policyVectorFile {
	t.Helper()
	data, err := os.ReadFile(filepath.Join(repoRoot(t), "spec", "vectors", "policy.json"))
	if err != nil {
		t.Fatalf("read policy vectors: %v", err)
	}
	var vectors policyVectorFile
	if err := unmarshalVectorJSON(data, &vectors); err != nil {
		t.Fatalf("decode policy vectors: %v", err)
	}
	return vectors
}

func compilePolicySchema(t *testing.T) *jsonschema.Schema {
	t.Helper()
	file, err := os.Open(filepath.Join(repoRoot(t), "packages", "core", "schema", "policy.schema.json"))
	if err != nil {
		t.Fatalf("open policy schema: %v", err)
	}
	defer file.Close()
	document, err := jsonschema.UnmarshalJSON(file)
	if err != nil {
		t.Fatalf("decode policy schema: %v", err)
	}
	compiler := jsonschema.NewCompiler()
	if err := compiler.AddResource("policy.schema.json", document); err != nil {
		t.Fatalf("add policy schema: %v", err)
	}
	schema, err := compiler.Compile("policy.schema.json")
	if err != nil {
		t.Fatalf("compile policy schema: %v", err)
	}
	return schema
}

func TestPolicyVectors(t *testing.T) {
	vectors := loadPolicyVectors(t)
	schema := compilePolicySchema(t)
	schemaGaps := map[string]bool{
		"invalid-invalid-time-zone":              true,
		"invalid-conflicting-rate-limit-options": true,
	}
	for _, vector := range vectors.Vectors {
		if vector.Error != nil {
			_, err := ParsePolicyDocument(vector.Policy)
			var loadErr *PolicyLoadError
			if !errors.As(err, &loadErr) {
				t.Fatalf("%s: expected PolicyLoadError, got %v", vector.Name, err)
			}
			if loadErr.Kind != PolicyLoadErrorValidation {
				t.Fatalf("%s: expected validation kind, got %s", vector.Name, loadErr.Kind)
			}
			matched := false
			for _, issue := range loadErr.Issues {
				if issue.Path == vector.Error.ExpectedPath {
					matched = true
					if len(vector.Error.Issues) > 0 && issue.Message != vector.Error.Issues[0].Message {
						t.Fatalf("%s: issue %s message = %q, want %q", vector.Name, issue.Path, issue.Message, vector.Error.Issues[0].Message)
					}
				}
			}
			if !matched {
				t.Fatalf("%s: expected issue at %s, got %+v", vector.Name, vector.Error.ExpectedPath, loadErr.Issues)
			}
		} else {
			policy, err := ParsePolicyDocument(vector.Policy)
			if err != nil {
				t.Fatalf("%s: unexpected parse error: %v", vector.Name, err)
			}
			if policy.PolicyVersion != PolicyVersion {
				t.Fatalf("%s: policyVersion = %d", vector.Name, policy.PolicyVersion)
			}
		}

		schemaErr := schema.Validate(vector.Policy)
		if vector.Error == nil && schemaErr != nil {
			t.Fatalf("%s: schema rejected valid policy: %v", vector.Name, schemaErr)
		}
		if vector.Error != nil && schemaErr == nil && !schemaGaps[vector.Name] {
			t.Fatalf("%s: schema accepted invalid policy outside known schema gaps", vector.Name)
		}
		if vector.Error != nil && schemaErr != nil && schemaGaps[vector.Name] {
			t.Logf("%s: schema now rejects this vector; remove it from schemaGaps", vector.Name)
		}
	}
}

func TestPolicyMigration(t *testing.T) {
	for name, document := range map[string]map[string]any{
		"missing-version": {"budgets": map[string]any{"daily": "100"}},
		"zero-version":    {"policyVersion": 0, "budgets": map[string]any{"daily": "100"}},
	} {
		policy, err := ParsePolicyDocument(document)
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if policy.PolicyVersion != 1 || policy.Budgets == nil || policy.Budgets.Daily == nil || *policy.Budgets.Daily != "100" {
			t.Fatalf("%s: unexpected migrated policy %+v", name, policy)
		}
	}
}

func TestPolicyLoaderErrors(t *testing.T) {
	dir := t.TempDir()
	missing := filepath.Join(dir, "missing.json")
	_, err := LoadPolicyFile(missing)
	var loadErr *PolicyLoadError
	if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorRead || loadErr.FilePath != missing {
		t.Fatalf("missing file error = %#v", err)
	}
	var tollwayErr *TollwayError
	if !errors.As(err, &tollwayErr) || tollwayErr.Code != ErrInvalidPolicy {
		t.Fatalf("missing file error does not wrap ErrInvalidPolicy")
	}

	badJSON := filepath.Join(dir, "bad.json")
	if err := os.WriteFile(badJSON, []byte("{"), 0o600); err != nil {
		t.Fatal(err)
	}
	_, err = LoadPolicyFile(badJSON)
	if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorJSON || loadErr.FilePath != badJSON {
		t.Fatalf("bad JSON error = %#v", err)
	}

	invalid := filepath.Join(dir, "invalid.json")
	if err := os.WriteFile(invalid, []byte(`{"policyVersion":1,"budgets":{"timezone":"Mars/Olympus"}}`), 0o600); err != nil {
		t.Fatal(err)
	}
	_, err = LoadPolicyFile(invalid)
	if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorValidation || loadErr.FilePath != invalid || len(loadErr.Issues) != 1 {
		t.Fatalf("invalid policy error = %#v", err)
	}
	if loadErr.Issues[0].Path != "budgets.timezone" || loadErr.Issues[0].Message != "expected a valid IANA time zone" {
		t.Fatalf("invalid timezone issue = %+v", loadErr.Issues[0])
	}

	_, err = ParsePolicy([]byte(`{"policyVersion":1} {}`))
	if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorJSON {
		t.Fatalf("trailing JSON error = %#v", err)
	}

	_, err = ParsePolicyDocument(map[string]any{"policyVersion": 1, "budgets": map[string]any{"timezone": "Local"}})
	if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorValidation {
		t.Fatalf("Local timezone error = %#v", err)
	}
	if len(loadErr.Issues) != 1 || loadErr.Issues[0].Path != "budgets.timezone" {
		t.Fatalf("Local timezone issues = %+v", loadErr.Issues)
	}
}

func TestPolicyValidationEdgeCases(t *testing.T) {
	invalid := []struct {
		name string
		doc  map[string]any
		path string
	}{
		{"duplicate-thresholds", map[string]any{"policyVersion": 1, "budgets": map[string]any{"warningThresholdsBps": []any{5000, 5000}}}, "budgets.warningThresholdsBps"},
		{"threshold-range", map[string]any{"policyVersion": 1, "budgets": map[string]any{"warningThresholdsBps": []any{10001}}}, "budgets.warningThresholdsBps.0"},
		{"threshold-empty", map[string]any{"policyVersion": 1, "budgets": map[string]any{"warningThresholdsBps": []any{}}}, "budgets.warningThresholdsBps"},
		{"unknown-model", map[string]any{"policyVersion": 1, "perModel": map[string]any{"other": map[string]any{}}}, "perModel.other"},
		{"smoothing-over-one", map[string]any{"policyVersion": 1, "anomaly": map[string]any{"adaptive": map[string]any{"kind": "ewma", "smoothing": map[string]any{"numerator": "3", "denominator": "2"}, "sensitivity": map[string]any{"numerator": "1", "denominator": "1"}, "warmupPeriods": 1}}}, "anomaly.adaptive.smoothing"},
		{"negative-budget", map[string]any{"policyVersion": 1, "budgets": map[string]any{"daily": "-1"}}, "budgets.daily"},
		{"rate-limit-zero-window", map[string]any{"policyVersion": 1, "rateLimit": map[string]any{"windows": []any{map[string]any{"windowSeconds": 0, "limit": 1}}}}, "rateLimit.windows.0.windowSeconds"},
		{"rate-limit-empty-windows", map[string]any{"policyVersion": 1, "rateLimit": map[string]any{"windows": []any{}}}, "rateLimit.windows"},
	}
	for _, tc := range invalid {
		_, err := ParsePolicyDocument(tc.doc)
		var loadErr *PolicyLoadError
		if !errors.As(err, &loadErr) || loadErr.Kind != PolicyLoadErrorValidation {
			t.Fatalf("%s: expected validation error, got %v", tc.name, err)
		}
		found := false
		for _, issue := range loadErr.Issues {
			if issue.Path == tc.path {
				found = true
			}
		}
		if !found {
			t.Fatalf("%s: expected issue at %s, got %+v", tc.name, tc.path, loadErr.Issues)
		}
	}

	for _, zone := range []string{"UTC", "America/New_York", "Europe/London"} {
		if _, err := ParsePolicyDocument(map[string]any{"policyVersion": 1, "budgets": map[string]any{"timezone": zone}}); err != nil {
			t.Fatalf("timezone %s rejected: %v", zone, err)
		}
	}
	for _, zone := range []string{"", " ", "Mars/Olympus", "Local", " UTC"} {
		if _, err := ParsePolicyDocument(map[string]any{"policyVersion": 1, "budgets": map[string]any{"timezone": zone}}); err == nil {
			t.Fatalf("timezone %q accepted", zone)
		}
	}

	if _, err := ParsePolicyDocument(map[string]any{"policyVersion": 1, "budgets": map[string]any{"daily": strings.Repeat("9", 100)}}); err != nil {
		t.Fatalf("large integer string rejected: %v", err)
	}
}
