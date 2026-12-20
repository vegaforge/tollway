package tollway

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/url"
	"testing"
)

func TestIsPreSendFailure(t *testing.T) {
	t.Run("pre-send failures", func(t *testing.T) {
		cases := []struct {
			name string
			err  error
		}{
			{name: "DNS lookup failure", err: &net.DNSError{Err: "no such host", Name: "facilitator.test"}},
			{name: "refused connection", err: &net.OpError{Op: "dial", Err: errors.New("connection refused")}},
			{name: "url wrapped refused", err: &url.Error{Op: "Post", URL: "https://facilitator.test", Err: &net.OpError{Op: "dial", Err: errors.New("connection refused")}}},
			{name: "TollwayError wrapped refused", err: WrapError(ErrFacilitatorUnavailable, "request failed", &url.Error{Op: "Post", URL: "https://facilitator.test", Err: &net.OpError{Op: "dial", Err: errors.New("connection refused")}})},
			{name: "ECONNREFUSED text", err: errors.New("Post: connect ECONNREFUSED 127.0.0.1:1234")},
			{name: "ENOTFOUND text", err: errors.New("lookup facilitator.test: no such host")},
		}
		for _, tc := range cases {
			t.Run(tc.name, func(t *testing.T) {
				if !IsPreSendFailure(tc.err) {
					t.Fatalf("IsPreSendFailure(%v) = false, want true", tc.err)
				}
			})
		}
	})

	t.Run("possibly received", func(t *testing.T) {
		cases := []struct {
			name string
			err  error
		}{
			{name: "nil", err: nil},
			{name: "reset", err: &net.OpError{Op: "read", Err: errors.New("connection reset by peer")}},
			{name: "reset text", err: errors.New("read: connection reset by peer")},
			{name: "deadline", err: context.DeadlineExceeded},
			{name: "url wrapped deadline", err: &url.Error{Op: "Post", URL: "https://facilitator.test", Err: context.DeadlineExceeded}},
			{name: "plain error", err: errors.New("socket hang up")},
			{name: "HTTP 500 TollwayError", err: NewError(ErrFacilitatorUnavailable, "facilitator /settle failed (500): boom")},
		}
		for _, tc := range cases {
			t.Run(tc.name, func(t *testing.T) {
				if IsPreSendFailure(tc.err) {
					t.Fatalf("IsPreSendFailure(%v) = true, want false", tc.err)
				}
			})
		}
	})
}

func TestIsNetworkFailure(t *testing.T) {
	networkErrors := []struct {
		name string
		err  error
	}{
		{name: "deadline", err: context.DeadlineExceeded},
		{name: "canceled", err: context.Canceled},
		{name: "url error", err: &url.Error{Op: "Post", URL: "https://facilitator.test", Err: errors.New("boom")}},
		{name: "net op", err: &net.OpError{Op: "read", Err: errors.New("boom")}},
		{name: "dns", err: &net.DNSError{Err: "no such host"}},
		{name: "wrapped refused", err: fmt.Errorf("failed: %w", errors.New("connect ECONNREFUSED 127.0.0.1:1"))},
		{name: "reset text", err: errors.New("drop: connection reset by peer")},
		{name: "headers timeout", err: errors.New("timeout awaiting response headers")},
	}
	for _, tc := range networkErrors {
		t.Run(tc.name, func(t *testing.T) {
			if !IsNetworkFailure(tc.err) {
				t.Fatalf("IsNetworkFailure(%v) = false, want true", tc.err)
			}
		})
	}

	notNetwork := []struct {
		name string
		err  error
	}{
		{name: "nil", err: nil},
		{name: "validation error", err: errors.New("invalid signature")},
		{name: "rejection", err: NewError(ErrPaymentFailed, "settlement rejected")},
	}
	for _, tc := range notNetwork {
		t.Run(tc.name, func(t *testing.T) {
			if IsNetworkFailure(tc.err) {
				t.Fatalf("IsNetworkFailure(%v) = true, want false", tc.err)
			}
		})
	}
}

func TestRootErrorMessage(t *testing.T) {
	if got := rootErrorMessage(nil); got != "" {
		t.Fatalf("rootErrorMessage(nil) = %q", got)
	}
	inner := errors.New("inner")
	outer := WrapError(ErrFacilitatorUnavailable, "outer", fmt.Errorf("middle: %w", inner))
	if got := rootErrorMessage(outer); got != "inner" {
		t.Fatalf("rootErrorMessage = %q, want inner", got)
	}
}
