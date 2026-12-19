package tollway

import (
	"fmt"
	"strings"
	"sync"
)

// Price names what a route costs. Policy is optional (nil for a flat fee).
// Amount is a canonical decimal-integer string (see ParseAmount).
type Price struct {
	Asset  string
	Amount string
	Policy *string
}

// Table maps {method, path-pattern} → Price. Patterns follow the same
// shape as the TS SDK: a literal path or a glob with `*` matching one
// segment and `**` matching any suffix.
type Table struct {
	mu      sync.RWMutex
	entries map[string]Price
}

// NewTable validates its input and rejects duplicates.
func NewTable(entries map[string]map[string]Price) (*Table, error) {
	t := &Table{entries: make(map[string]Price)}
	for method, byPath := range entries {
		m := strings.ToUpper(strings.TrimSpace(method))
		if m == "" {
			return nil, fmt.Errorf("tollway: empty method in route table")
		}
		for path, price := range byPath {
			if path == "" {
				return nil, fmt.Errorf("tollway: empty path for method %s", m)
			}
			if price.Amount == "" || price.Amount == "0" {
				return nil, fmt.Errorf("tollway: zero price for %s %s", m, path)
			}
			key := m + " " + path
			if _, dup := t.entries[key]; dup {
				return nil, fmt.Errorf("tollway: duplicate route %s", key)
			}
			t.entries[key] = price
		}
	}
	return t, nil
}

// Lookup finds the first pattern that matches. Longer (more literal)
// patterns beat shorter ones.
func (t *Table) Lookup(method, path string) (Price, bool) {
	t.mu.RLock()
	defer t.mu.RUnlock()
	m := strings.ToUpper(method)
	var best Price
	bestLen := -1
	for key, price := range t.entries {
		mk, pk, ok := strings.Cut(key, " ")
		if !ok || mk != m {
			continue
		}
		if matchPattern(pk, path) && len(pk) > bestLen {
			best = price
			bestLen = len(pk)
		}
	}
	return best, bestLen >= 0
}

func matchPattern(pat, path string) bool {
	if pat == path {
		return true
	}
	if strings.HasSuffix(pat, "/**") {
		prefix := strings.TrimSuffix(pat, "/**")
		return strings.HasPrefix(path, prefix+"/") || path == prefix
	}
	patSegs := strings.Split(strings.Trim(pat, "/"), "/")
	pathSegs := strings.Split(strings.Trim(path, "/"), "/")
	if len(patSegs) != len(pathSegs) {
		return false
	}
	for i, seg := range patSegs {
		if seg == "*" {
			continue
		}
		if seg != pathSegs[i] {
			return false
		}
	}
	return true
}
