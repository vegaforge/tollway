package tollway

import (
	"encoding/json"
	"os"
	"path/filepath"
	"testing"
)

func LoadVector(t *testing.T, name string) []byte {
	t.Helper()
	root := repoRoot(t)
	b, err := os.ReadFile(filepath.Join(root, "spec", "vectors", name))
	if err != nil {
		t.Fatalf("read vector %s: %v", name, err)
	}
	return b
}

func LoadVectorJSON(t *testing.T, name string, v any) {
	t.Helper()
	b := LoadVector(t, name)
	if err := json.Unmarshal(b, v); err != nil {
		t.Fatalf("parse vector %s: %v", name, err)
	}
}

func TestLoadVectorsSmoke(t *testing.T) {
	names := []string{"canonical-and-ed25519.json", "headers.json", "numbers.json", "offers.json", "policy.json", "receipts.json"}
	for _, name := range names {
		var raw any
		LoadVectorJSON(t, name, &raw)
		if raw == nil {
			t.Fatalf("vector %s decoded nil", name)
		}
	}
}
