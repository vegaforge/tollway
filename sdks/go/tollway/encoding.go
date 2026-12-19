package tollway

import (
	"encoding/base64"
	"errors"
	"strings"
)

func UTF8Bytes(s string) []byte { return []byte(s) }

func BytesToBase64URL(b []byte) string {
	return base64.RawURLEncoding.EncodeToString(b)
}

// Base64URLToBytes decodes base64url (unpadded or padded) and rejects '+'/'/'.
func Base64URLToBytes(s string) ([]byte, error) {
	if s == "" {
		return []byte{}, nil
	}
	if strings.ContainsAny(s, "+/") {
		return nil, errors.New("invalid base64url alphabet")
	}
	if b, err := base64.RawURLEncoding.DecodeString(s); err == nil {
		return b, nil
	}
	b, err := base64.URLEncoding.DecodeString(s)
	if err != nil {
		return nil, err
	}
	return b, nil
}

func BytesToBase64Std(b []byte) string {
	return base64.StdEncoding.EncodeToString(b)
}

// Base64StdToBytes decodes standard base64 and rejects base64url alphabet.
func Base64StdToBytes(s string) ([]byte, error) {
	if s == "" {
		return []byte{}, nil
	}
	if strings.ContainsAny(s, "-_") {
		return nil, errors.New("invalid base64 alphabet")
	}
	if b, err := base64.StdEncoding.DecodeString(s); err == nil {
		return b, nil
	}
	b, err := base64.RawStdEncoding.DecodeString(s)
	if err != nil {
		return nil, err
	}
	return b, nil
}
