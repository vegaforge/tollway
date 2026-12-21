# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# Stage 1 – build
#   Install all workspace dependencies and build the service and the workspace
#   packages it depends on. Then use `pnpm deploy` to produce a self-contained
#   directory with the resolved production dependencies and the built output,
#   with every workspace:* reference rewritten to a real version. Only that
#   directory lands in the runtime stage.
# ---------------------------------------------------------------------------
FROM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS build

WORKDIR /repo

# Install pnpm at the exact version the lockfile was produced with. Node 25 and
# later no longer bundle corepack, so npm (which the image does ship) installs it.
RUN npm install --global pnpm@12.30.1

# Copy workspace manifests first so this layer is cache-valid until any
# package.json or the lockfile changes.
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY packages/service/package.json      ./packages/service/
COPY packages/core/package.json         ./packages/core/
COPY packages/channels/package.json     ./packages/channels/
COPY packages/observability/package.json ./packages/observability/

RUN pnpm install --frozen-lockfile --ignore-scripts

# Copy the sources that need to be compiled.
COPY packages/service/      ./packages/service/
COPY packages/core/         ./packages/core/
COPY packages/channels/     ./packages/channels/
COPY packages/observability/ ./packages/observability/
COPY tsconfig.base.json ./

# Build the service and all workspace packages it depends on.
RUN pnpm --filter "@vegaforge/tollway-service^..." build && \
    pnpm --filter @vegaforge/tollway-service build

# Produce a self-contained deployment directory: resolved prod deps (no
# workspace: protocol), no devDependencies, and the compiled dist output.
RUN pnpm deploy --filter @vegaforge/tollway-service --prod --legacy /deploy

# ---------------------------------------------------------------------------
# Stage 2 – runtime
#   The deployed directory is the entire runtime: dist/ and node_modules/ with
#   real (non-workspace) dependency versions. No build tooling is present.
#   The process runs as the built-in unprivileged `node` user (uid 1000).
# ---------------------------------------------------------------------------
FROM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33

WORKDIR /app

COPY --from=build /deploy ./

ENV NODE_ENV=production \
    TOLLWAY_SERVICE_HOST=0.0.0.0

USER node

EXPOSE 8787

HEALTHCHECK --interval=15s --timeout=5s --start-period=10s --retries=3 \
  CMD wget -qO- http://127.0.0.1:${TOLLWAY_SERVICE_PORT:-8787}/healthz || exit 1

CMD ["node", "dist/bin.js"]
