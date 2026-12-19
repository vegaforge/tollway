# Go SDK: native fuzz tests for untrusted-input parsers

- Adds `go test -fuzz` targets in `sdks/go/tollway/fuzz_test.go` for `ParseAmount`, base64url and base64 decoding, and the Stellar address, asset and CAIP-2 helpers.
- No public API change.
- Partial for #480: header decode, challenge parse, receipt parse and verify, key-set parse and policy load do not exist on `dev` yet, so they are not covered. Seed corpora from `spec/vectors/` and CI wiring are not included.
