package tollway

import (
	"bytes"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math"
	"sort"
	"strconv"
	"strings"
	"unicode/utf16"
	"unicode/utf8"
)

// CanonicalJSON returns the RFC 8785 canonical JSON encoding of value.
func CanonicalJSON(value any) (string, error) {
	var out strings.Builder
	if err := writeCanonicalValue(&out, value, "$"); err != nil {
		return "", err
	}
	return out.String(), nil
}

// CanonicalBytes returns the UTF-8 bytes of the RFC 8785 canonical JSON encoding.
func CanonicalBytes(value any) ([]byte, error) {
	text, err := CanonicalJSON(value)
	if err != nil {
		return nil, err
	}
	return []byte(text), nil
}

// SHA256Hex returns the lowercase hexadecimal SHA-256 digest of data.
func SHA256Hex(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])
}

func canonicalError(path, subject, detail string) *TollwayError {
	message := fmt.Sprintf("%s at %s", subject, path)
	if detail != "" {
		message += ": " + detail
	}
	return NewError(ErrCanonicalizationFailed, message)
}

func writeCanonicalValue(out *strings.Builder, value any, path string) error {
	switch v := value.(type) {
	case nil:
		out.WriteString("null")
		return nil
	case bool:
		if v {
			out.WriteString("true")
		} else {
			out.WriteString("false")
		}
		return nil
	case string:
		if !utf8.ValidString(v) {
			return canonicalError(path, "invalid UTF-8 string", "")
		}
		writeCanonicalString(out, v)
		return nil
	case json.Number:
		number, err := strconv.ParseFloat(v.String(), 64)
		if err != nil {
			return canonicalError(path, "invalid number", err.Error())
		}
		formatted, err := canonicalNumber(number)
		if err != nil {
			return canonicalError(path, "invalid number", err.Error())
		}
		out.WriteString(formatted)
		return nil
	case float64:
		formatted, err := canonicalNumber(v)
		if err != nil {
			return canonicalError(path, "invalid number", err.Error())
		}
		out.WriteString(formatted)
		return nil
	case float32:
		formatted, err := canonicalNumber(float64(v))
		if err != nil {
			return canonicalError(path, "invalid number", err.Error())
		}
		out.WriteString(formatted)
		return nil
	case int:
		out.WriteString(strconv.Itoa(v))
		return nil
	case int8:
		out.WriteString(strconv.FormatInt(int64(v), 10))
		return nil
	case int16:
		out.WriteString(strconv.FormatInt(int64(v), 10))
		return nil
	case int32:
		out.WriteString(strconv.FormatInt(int64(v), 10))
		return nil
	case int64:
		out.WriteString(strconv.FormatInt(v, 10))
		return nil
	case uint:
		out.WriteString(strconv.FormatUint(uint64(v), 10))
		return nil
	case uint8:
		out.WriteString(strconv.FormatUint(uint64(v), 10))
		return nil
	case uint16:
		out.WriteString(strconv.FormatUint(uint64(v), 10))
		return nil
	case uint32:
		out.WriteString(strconv.FormatUint(uint64(v), 10))
		return nil
	case uint64:
		out.WriteString(strconv.FormatUint(v, 10))
		return nil
	case []any:
		return writeCanonicalArray(out, v, path)
	case map[string]any:
		return writeCanonicalObject(out, v, path)
	default:
		return writeCanonicalFallback(out, value, path)
	}
}

func writeCanonicalArray(out *strings.Builder, values []any, path string) error {
	out.WriteByte('[')
	for index, value := range values {
		if index > 0 {
			out.WriteByte(',')
		}
		if err := writeCanonicalValue(out, value, fmt.Sprintf("%s[%d]", path, index)); err != nil {
			return err
		}
	}
	out.WriteByte(']')
	return nil
}

func writeCanonicalObject(out *strings.Builder, object map[string]any, path string) error {
	keys := make([]string, 0, len(object))
	for key := range object {
		if !utf8.ValidString(key) {
			return canonicalError(path, "invalid UTF-8 object key", "")
		}
		keys = append(keys, key)
	}
	sort.Slice(keys, func(i, j int) bool {
		return compareUTF16(keys[i], keys[j]) < 0
	})
	out.WriteByte('{')
	for index, key := range keys {
		if index > 0 {
			out.WriteByte(',')
		}
		writeCanonicalString(out, key)
		out.WriteByte(':')
		if err := writeCanonicalValue(out, object[key], path+"."+key); err != nil {
			return err
		}
	}
	out.WriteByte('}')
	return nil
}

func writeCanonicalFallback(out *strings.Builder, value any, path string) error {
	encoded, err := json.Marshal(value)
	if err != nil {
		return canonicalError(path, "unsupported value", err.Error())
	}
	decoder := json.NewDecoder(bytes.NewReader(encoded))
	decoder.UseNumber()
	var decoded any
	if err := decoder.Decode(&decoded); err != nil {
		return canonicalError(path, "unsupported value", err.Error())
	}
	return writeCanonicalValue(out, decoded, path)
}

func writeCanonicalString(out *strings.Builder, value string) {
	out.WriteByte('"')
	for _, r := range value {
		switch r {
		case '"':
			out.WriteString(`\"`)
		case '\\':
			out.WriteString(`\\`)
		case '\b':
			out.WriteString(`\b`)
		case '\f':
			out.WriteString(`\f`)
		case '\n':
			out.WriteString(`\n`)
		case '\r':
			out.WriteString(`\r`)
		case '\t':
			out.WriteString(`\t`)
		default:
			if r < 0x20 {
				out.WriteString(fmt.Sprintf(`\u%04x`, r))
			} else {
				out.WriteRune(r)
			}
		}
	}
	out.WriteByte('"')
}

func compareUTF16(a, b string) int {
	ua := utf16.Encode([]rune(a))
	ub := utf16.Encode([]rune(b))
	limit := len(ua)
	if len(ub) < limit {
		limit = len(ub)
	}
	for i := 0; i < limit; i++ {
		if ua[i] != ub[i] {
			if ua[i] < ub[i] {
				return -1
			}
			return 1
		}
	}
	switch {
	case len(ua) < len(ub):
		return -1
	case len(ua) > len(ub):
		return 1
	default:
		return 0
	}
}

func canonicalNumber(value float64) (string, error) {
	if math.IsNaN(value) || math.IsInf(value, 0) {
		return "", fmt.Errorf("non-finite number")
	}
	if value == 0 {
		return "0", nil
	}
	negative := value < 0
	if negative {
		value = -value
	}
	scientific := strconv.FormatFloat(value, 'e', -1, 64)
	exponentIndex := strings.IndexByte(scientific, 'e')
	if exponentIndex < 0 {
		return "", fmt.Errorf("unexpected number format %q", scientific)
	}
	mantissa := scientific[:exponentIndex]
	exponent, err := strconv.Atoi(scientific[exponentIndex+1:])
	if err != nil {
		return "", fmt.Errorf("unexpected number format %q", scientific)
	}
	digits := strings.Replace(mantissa, ".", "", 1)
	k := len(digits)
	n := exponent + 1
	var result string
	switch {
	case k <= n && n <= 21:
		result = digits + strings.Repeat("0", n-k)
	case 0 < n && n <= 21:
		result = digits[:n] + "." + digits[n:]
	case -6 < n && n <= 0:
		result = "0." + strings.Repeat("0", -n) + digits
	default:
		exponentValue := n - 1
		sign := "+"
		if exponentValue < 0 {
			sign = "-"
			exponentValue = -exponentValue
		}
		if k == 1 {
			result = digits + "e" + sign + strconv.Itoa(exponentValue)
		} else {
			result = digits[:1] + "." + digits[1:] + "e" + sign + strconv.Itoa(exponentValue)
		}
	}
	if negative {
		result = "-" + result
	}
	return result, nil
}
