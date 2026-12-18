FROM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400 AS build
WORKDIR /repo
RUN corepack enable && corepack prepare pnpm@10.28.2 --activate
COPY . .
RUN pnpm install --frozen-lockfile --ignore-scripts
RUN pnpm --filter @vegaforge/tollway-mock-facilitator build

FROM node:22-alpine@sha256:83d923b3c7447fd998cbada9d918d67f64efc7375a104f4ce681f0e8cd496400
WORKDIR /app
COPY --from=build /repo/tools/mock-facilitator/dist ./dist
ENV NODE_ENV=production \
    MOCK_FACILITATOR_HOST=127.0.0.1 \
    MOCK_FACILITATOR_PORT=8080 \
    MOCK_FACILITATOR_NETWORK=stellar:testnet
USER node
EXPOSE 8080
CMD ["node", "dist/index.js"]
