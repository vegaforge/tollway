package tollway

import (
	"math/big"
	"strings"
)

// ParseAmount validates a decimal integer string amount and returns the canonical string.
// Rejects signs, whitespace, exponents, decimals, empty strings.
func ParseAmount(s string) (string, error) {
	if s == "" {
		return "", NewError(ErrInvalidAmount, "amount must be a non-empty integer string")
	}
	if strings.TrimSpace(s) != s {
		return "", NewError(ErrInvalidAmount, "amount must not contain whitespace")
	}
	if strings.HasPrefix(s, "+") || strings.HasPrefix(s, "-") {
		return "", NewError(ErrInvalidAmount, "amount must not include a sign")
	}
	for i := 0; i < len(s); i++ {
		c := s[i]
		if c < '0' || c > '9' {
			return "", NewError(ErrInvalidAmount, "amount must be an integer string")
		}
	}
	n := new(big.Int)
	if _, ok := n.SetString(s, 10); !ok {
		return "", NewError(ErrInvalidAmount, "amount must be an integer string")
	}
	canonical := n.String()
	if canonical != s {
		return "", NewError(ErrInvalidAmount, "amount must be a canonical integer string")
	}
	return canonical, nil
}

func addAmountStrings(a, b string) (string, error) {
	aa, err := ParseAmount(a)
	if err != nil {
		return "", err
	}
	bb, err := ParseAmount(b)
	if err != nil {
		return "", err
	}
	ai := new(big.Int)
	bi := new(big.Int)
	ai.SetString(aa, 10)
	bi.SetString(bb, 10)
	return new(big.Int).Add(ai, bi).String(), nil
}

func compareAmountStrings(a, b string) (int, error) {
	aa, err := ParseAmount(a)
	if err != nil {
		return 0, err
	}
	bb, err := ParseAmount(b)
	if err != nil {
		return 0, err
	}
	ai := new(big.Int)
	bi := new(big.Int)
	ai.SetString(aa, 10)
	bi.SetString(bb, 10)
	return ai.Cmp(bi), nil
}
