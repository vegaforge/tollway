package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"net/url"
	"os"
	"strings"
	"time"
)

// Config is the gateway's route table and runtime settings. It is read from a
// JSON file and decoded strictly: unknown fields are rejected at startup (#478).
// Signer keys are never stored here; SignerKeyEnv names the environment
// variable that holds the key.
type Config struct {
	Listen        string        `json:"listen"`
	Upstream      string        `json:"upstream"`
	ReceiptHeader string        `json:"receiptHeader"`
	SignerKeyEnv  string        `json:"signerKeyEnv"`
	Routes        []Route       `json:"routes"`
	Timeouts      Timeouts      `json:"timeouts"`
	MaxBodyBytes  int64         `json:"maxBodyBytes"`
}

// Route prices one method and path prefix.
type Route struct {
	Method     string `json:"method"`
	PathPrefix string `json:"pathPrefix"`
	Price      string `json:"price"`
}

// Timeouts are durations as strings, for example "5s".
type Timeouts struct {
	ReadHeader string `json:"readHeader"`
	Upstream   string `json:"upstream"`
	Shutdown   string `json:"shutdown"`
}

// LoadConfig reads and validates a gateway config file.
func LoadConfig(path string) (*Config, error) {
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil, fmt.Errorf("read config: %w", err)
	}
	return ParseConfig(raw)
}

// ParseConfig decodes and validates config bytes.
func ParseConfig(raw []byte) (*Config, error) {
	dec := json.NewDecoder(bytes.NewReader(raw))
	dec.DisallowUnknownFields()
	var cfg Config
	if err := dec.Decode(&cfg); err != nil {
		return nil, fmt.Errorf("decode config: %w", err)
	}
	if dec.More() {
		return nil, errors.New("config: trailing data after the JSON object")
	}
	if err := cfg.Validate(); err != nil {
		return nil, err
	}
	return &cfg, nil
}

// Validate checks every field and returns the first problem found.
func (c *Config) Validate() error {
	if c.Listen == "" {
		return errors.New("config: listen is required")
	}
	u, err := url.Parse(c.Upstream)
	if err != nil || (u.Scheme != "http" && u.Scheme != "https") || u.Host == "" {
		return errors.New("config: upstream must be an absolute http(s) URL")
	}
	if c.ReceiptHeader == "" {
		return errors.New("config: receiptHeader is required")
	}
	if c.SignerKeyEnv == "" {
		return errors.New("config: signerKeyEnv is required")
	}
	if len(c.Routes) == 0 {
		return errors.New("config: at least one route is required")
	}
	seen := make(map[string]bool, len(c.Routes))
	for i, r := range c.Routes {
		if r.Method == "" || r.PathPrefix == "" || !strings.HasPrefix(r.PathPrefix, "/") {
			return fmt.Errorf("config: route %d needs a method and an absolute pathPrefix", i)
		}
		if r.Price == "" {
			return fmt.Errorf("config: route %d needs a price", i)
		}
		key := r.Method + " " + r.PathPrefix
		if seen[key] {
			return fmt.Errorf("config: duplicate route %q", key)
		}
		seen[key] = true
	}
	for name, v := range map[string]string{
		"timeouts.readHeader": c.Timeouts.ReadHeader,
		"timeouts.upstream":   c.Timeouts.Upstream,
		"timeouts.shutdown":   c.Timeouts.Shutdown,
	} {
		d, err := time.ParseDuration(v)
		if err != nil || d <= 0 {
			return fmt.Errorf("config: %s must be a positive duration", name)
		}
	}
	if c.MaxBodyBytes <= 0 {
		return errors.New("config: maxBodyBytes must be positive")
	}
	return nil
}

// SignerKey reads the signer key from the environment variable named in the config.
func (c *Config) SignerKey() (string, error) {
	v := os.Getenv(c.SignerKeyEnv)
	if v == "" {
		return "", fmt.Errorf("signer key: environment variable %s is empty", c.SignerKeyEnv)
	}
	return v, nil
}
