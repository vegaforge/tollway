FROM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS build
WORKDIR /repo
# Node 25 and later no longer bundle corepack, so npm installs pnpm.
RUN npm install --global pnpm@12.30.1
COPY . .
RUN pnpm install --frozen-lockfile --ignore-scripts
RUN pnpm --filter @vegaforge/tollway-mock-facilitator build

FROM node:26-alpine@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33
WORKDIR /app
COPY --from=build /repo/tools/mock-facilitator/dist ./dist
ENV NODE_ENV=production \
    MOCK_FACILITATOR_HOST=127.0.0.1 \
    MOCK_FACILITATOR_PORT=8080 \
    MOCK_FACILITATOR_NETWORK=stellar:testnet
USER node
EXPOSE 8080
CMD ["node", "dist/index.js"]
