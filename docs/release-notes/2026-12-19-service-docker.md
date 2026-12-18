---
date: 2026-12-19
feature: Dockerfile, Compose stack, and CI image build for tollway-service
scope: feat
packages: ["@vegaforge/tollway-service"]
scenario-impact: none
---

# Docker support for tollway-service

`packages/service` now ships a production-ready Docker image alongside its npm package.

A multi-stage `Dockerfile` builds the service from the monorepo source and produces a minimal Alpine runtime image. The final image runs as the unprivileged `node` user with only production dependencies installed, and exposes a `HEALTHCHECK` that hits `/healthz`.

A `docker-compose.yml` at the repo root starts the service together with PostgreSQL 17 and Redis 7. Each service has a Docker health check; Compose waits for both stores to be healthy before starting the service container. Named volumes keep database and cache data across restarts. `docker compose down --volumes` wipes them when a clean slate is needed.

A new `docs/docker.md` guide walks through the full local setup: generating an API key and its hash, starting the stack with `docker compose up --build`, verifying the service with `/healthz`, `/readyz` and `/v1/whoami`, and common maintenance commands.

The `.env.example` file at the repo root documents every environment variable the compose stack reads.

A new `service-image` CI job in `.github/workflows/ci.yml` builds the image on every push and pull request that touches the service, its workspace dependencies, or the compose file. The job follows the same path-change skip pattern as the existing `mock-facilitator-image` job. It is added to the `quality` aggregate gate so the build must pass before a pull request can merge.

Closes #360.
