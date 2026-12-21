# Build context: sdks/go. Build the gateway (default) or the sample upstream:
#   docker build -f cmd/tollway-gateway/Dockerfile -t tollway-gateway sdks/go
#   docker build -f cmd/tollway-gateway/Dockerfile --build-arg PKG=./examples/gateway/upstream -t sample-upstream sdks/go
FROM golang:1.27-alpine@sha256:8a75a689dd0c842764e6df05ff6d8a06fd2c2824f3668352f747bef28e6b39fa AS build
ARG PKG=./cmd/tollway-gateway
WORKDIR /src
COPY go.mod ./
COPY . .
RUN CGO_ENABLED=0 go build -trimpath -ldflags="-s -w" -o /out/app "$PKG"

FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
COPY --from=build /out/app /app
USER nonroot:nonroot
ENTRYPOINT ["/app"]
