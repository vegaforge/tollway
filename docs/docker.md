# Running the Tollway service stack locally

This guide walks you through building and running `tollway-service` together with PostgreSQL and Redis using Docker Compose. It assumes Docker Desktop or Docker Engine with the Compose plugin is installed on your machine.

## Prerequisites

- Docker Engine 24+ (or Docker Desktop 4.26+) with the Compose plugin
- `openssl` on your `PATH` (available on macOS, Linux and Git Bash on Windows)

## Quick start

### 1. Copy and edit the environment file

```bash
cp .env.example .env
```

Open `.env`. The only field you must fill in is `TOLLWAY_SERVICE_API_KEYS`. Generate a key and its SHA-256 hash:

```bash
KEY=$(openssl rand -base64 32)
HASH=$(printf '%s' "$KEY" | docker compose run --rm service node dist/bin.js hash-key)
echo "Key   : $KEY"
echo "Hash  : $HASH"
```

Replace `<sha256-hash-of-your-key>` in `TOLLWAY_SERVICE_API_KEYS` with the printed hash. Keep `$KEY` — that is the value you will put in `Authorization: Bearer …` headers.

### 2. Start the stack

```bash
docker compose up --build
```

Compose builds the service image, waits for PostgreSQL and Redis to pass their health checks, then starts the service. When you see a line like:

```
service-1  | {"level":"info","msg":"listening","host":"0.0.0.0","port":8787}
```

the service is ready.

### 3. Verify it is running

```bash
# Liveness check (no auth required)
curl http://localhost:8787/healthz

# Readiness check (checks every backing store)
curl http://localhost:8787/readyz

# Authenticated request – replace $KEY with the key you generated above
curl -H "Authorization: Bearer $KEY" http://localhost:8787/v1/whoami
```

A successful `/v1/whoami` response looks like:

```json
{ "name": "dev", "orgId": "local", "projectId": "default", "scopes": ["read","ingest","admin"] }
```

Every port is published on `127.0.0.1` only, so the stack is reachable from your machine and not from the network. Do not change that while PostgreSQL has its development password and Redis has none.

## Stack layout

| Service | Image | Local port | Purpose |
| --- | --- | --- | --- |
| `service` | `tollway-service:local` (built from `packages/service/Dockerfile`) | 8787 | The Tollway HTTP API |
| `postgres` | `postgres:17-alpine` | 5432 | Persistent store (used by future PostgreSQL-backed stores) |
| `redis` | `redis:7-alpine` | 6379 | Persistent store (used by future Redis-backed stores) |

The service today uses in-memory stores, so data lasts only for the lifetime of the container. PostgreSQL and Redis are wired into the compose file now so the topology matches a real deployment from the start.

## Environment variables

All service configuration is documented in [`packages/service/README.md`](../packages/service/README.md). The most important variables for a local run:

| Variable | Required | Notes |
| --- | --- | --- |
| `TOLLWAY_SERVICE_API_KEYS` | yes | JSON array of tenant keys; at least one entry |
| `TOLLWAY_SERVICE_CURSOR_SECRET` | recommended | 32+ character HMAC secret; required for multi-replica |
| `TOLLWAY_SERVICE_OPERATOR_KEYS` | no | Operator keys for `GET /v1/admin/tenants` |
| `POSTGRES_PASSWORD` | no | Defaults to `tollway_dev` for local development only |

## Stopping the stack

```bash
# Stop containers but keep the named volumes (data is preserved)
docker compose down

# Stop and delete volumes (wipes PostgreSQL and Redis data)
docker compose down --volumes
```

## Rebuilding the image

After editing `packages/service/` source files, rebuild:

```bash
docker compose up --build
```

Compose only rebuilds layers whose inputs changed, so incremental rebuilds are fast.

## Health checks

Both `postgres` and `redis` expose health checks. Compose waits for `service_healthy` before starting the service container, so the service never starts against an unready database or cache.

The service itself exposes two health endpoints:

- `GET /healthz` – always 200 while the process is running (liveness).
- `GET /readyz` – 200 when every configured backing store is reachable (readiness). With the default in-memory stores this is always 200; it becomes meaningful once PostgreSQL- or Redis-backed stores are configured.

## Useful commands

```bash
# Follow the service log only
docker compose logs -f service

# Open a psql session on the local PostgreSQL
docker compose exec postgres psql -U tollway -d tollway

# Ping Redis
docker compose exec redis redis-cli ping

# Hash a new API key without starting the full stack
printf '%s' "$MY_KEY" | docker compose run --rm service node dist/bin.js hash-key
```
