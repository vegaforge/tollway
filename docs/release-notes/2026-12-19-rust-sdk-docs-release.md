# Rust SDK docs, examples, and release workflow

- Added Rust SDK docs page (`apps/web/src/content/docs/sdks/rust.mdx`) with install/usage notes for agent pay and service/gate integration surfaces.
- Added runnable-style Rust examples under `sdks/rust/examples/` (`agent.rs`, `agent_pay.rs`, `axum_service.rs`) for agent and service flows.
- Added `sdks/rust/README.md` updates for docs/examples/release commands and noted missing live-service pieces explicitly.
- Added release workflow `.github/workflows/release-rust.yml` for `sdks/rust/vX.Y.Z` tags with dependency-ordered publish and GitHub OIDC trusted publishing (`cargo publish` using OIDC token exchange). Includes `cargo-semver-checks` in CI job.
- Added CI workflow update for Rust semver checks (where configured).

Closes #455
