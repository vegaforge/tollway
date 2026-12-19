# Go SDK scaffold and budget reservations

- Scaffolded `sdks/go` (module `github.com/vegaforge/tollway/sdks/go`): README, local preflight script (`gofmt`, `go vet`, `go test -race`, `golangci-lint`, `govulncheck`), `golangci-lint` config, and a test helper that loads `spec/vectors/*.json` from the repo root.
- Added ADR pair `docs/adr/ADR-2026-12-19-go-sdk.md` and `docs/adr/ADR-2026-12-19-go-sdk-for-dummies.md` defining Go module layout, naming, error model, context-based I/O, vector loading, minimum Go version, and dependency policy.
- Added a concurrency-safe in-memory budget reservation store (`ReservationStore` / `MemoryReservationStore`) that holds spend before payment, commits on success, and releases on provable failure; ambiguous outcomes are not released (hold remains until expiry/commit recovery) to avoid under-counting spend.
- Tests cover concurrent holds (100 contenders, budget fits 10), failed-settlement release, commit idempotency, and expiry/crash recovery.

Closes #456
Closes #463
