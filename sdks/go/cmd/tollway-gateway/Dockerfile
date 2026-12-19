# Build context: sdks/go. Build the gateway (default) or the sample upstream:
#   docker build -f cmd/tollway-gateway/Dockerfile -t tollway-gateway sdks/go
#   docker build -f cmd/tollway-gateway/Dockerfile --build-arg PKG=./examples/gateway/upstream -t sample-upstream sdks/go
FROM golang:1.22-alpine@sha256:1699c10032ca2582ec89a24a1312d986a3f094aed3d5c1147b19880afe40e052 AS build
ARG PKG=./cmd/tollway-gateway
WORKDIR /src
COPY go.mod ./
COPY . .
RUN CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o /out/app "$PKG"

FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
COPY --from=build /out/app /app
USER nonroot:nonroot
ENTRYPOINT ["/app"]
