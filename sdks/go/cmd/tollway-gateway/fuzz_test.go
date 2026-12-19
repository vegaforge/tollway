package main

import (
	"encoding/json"
	"testing"
)

// FuzzParseConfig checks that ParseConfig never panics on arbitrary bytes, and
// that any config it accepts passes Validate again and survives a JSON round trip.
func FuzzParseConfig(f *testing.F) {
	f.Add([]byte(validConfig))
	f.Add([]byte(`{}`))
	f.Add([]byte(``))
	f.Add([]byte(validConfig + `{}`))
	f.Fuzz(func(t *testing.T, data []byte) {
		cfg, err := ParseConfig(data)
		if err != nil {
			return
		}
		if err := cfg.Validate(); err != nil {
			t.Fatalf("accepted config fails Validate: %v", err)
		}
		out, err := json.Marshal(cfg)
		if err != nil {
			t.Fatalf("marshal: %v", err)
		}
		if _, err := ParseConfig(out); err != nil {
			t.Fatalf("round trip rejected: %v", err)
		}
	})
}
