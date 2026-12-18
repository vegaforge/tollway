# Mock x402 facilitator

A deterministic HTTP facilitator for SDK integration tests. It speaks the x402
V2 `/verify`, `/settle` and `/supported` shapes. It verifies shape, not
signatures, holds no keys, never touches a chain and refuses a mainnet network
at startup. It is not a facilitator for real payments.

## Run locally

From the repository root:

```bash
pnpm install --frozen-lockfile
pnpm --filter @vegaforge/tollway-mock-facilitator dev
```

The server binds `127.0.0.1:8080` by default. Configuration is through the
environment:

| Variable | Default | Meaning |
| --- | --- | --- |
| `MOCK_FACILITATOR_HOST` | `127.0.0.1` | Bind address |
| `MOCK_FACILITATOR_PORT` | `8080` | Bind port |
| `MOCK_FACILITATOR_NETWORK` | `stellar:testnet` | `stellar:testnet` or `stellar:*`; mainnet is refused |
| `MOCK_FACILITATOR_FAULT` | `none` | Initial failure mode |
| `MOCK_FACILITATOR_SETTLE_DELAY_MS` | `10000` | How long `settle-timeout` holds a response |

Build and run the container (the base image is pinned by digest and the
process runs as the non-root `node` user):

```bash
docker build -f tools/mock-facilitator/Dockerfile -t tollway-mock-facilitator .
docker run --rm -p 127.0.0.1:8080:8080 tollway-mock-facilitator
```

Publishing a port on `127.0.0.1` keeps the test facilitator off the network.
Tests that start the container from another language should check readiness at
`GET /healthz` before sending a payment.

## Control and recording

`POST /_control` sets a failure mode and can clear the recording:

```json
{"fault": "verify-reject", "settleDelayMs": 10000, "clearCalls": true}
```

`GET /_calls` is read-only and returns every `/verify`, `/settle` and
`/supported` call in order, with its request, response, status and the fault
that was active. Other methods on `/_calls` return `405`. A fault can also be
set for one request with the `x-mock-facilitator-fault` header; the delay can
be set with `x-mock-facilitator-delay-ms`.

| Fault | Response | Error the gate should surface |
| --- | --- | --- |
| `none` | Valid verify and successful settle | none |
| `verify-reject` | `{"isValid":false,"invalidReason":"verify rejected by mock"}` | `payment-invalid` |
| `settle-fail` | `{"success":false,"errorReason":"settle failed by mock"}` | `settlement-failed` |
| `settle-timeout` | No response for the configured delay | `settlement-unknown` after the gate's settle deadline |
| `settle-invalid-body` | `{"success":"yes","transaction":42}` | `facilitator-invalid-response` |
| `unsupported-network` | `/supported` advertises `stellar:unsupported`; verify rejects | `facilitator-unsupported` or `payment-invalid` |

A body that does not match the x402 V2 shapes gets `400` with
`payment-malformed`.

## Use from each language

Each SDK test suite starts the service, waits for `/healthz`, points its
facilitator client at `http://127.0.0.1:<port>`, then reads `/_calls` to assert
what was settled.

Python (`httpx` or the SDK's facilitator client):

```python
import httpx

base = "http://127.0.0.1:8080"
httpx.post(f"{base}/_control", json={"fault": "none", "clearCalls": True}).raise_for_status()
result = httpx.post(f"{base}/verify", json={"paymentPayload": payload, "paymentRequirements": requirements})
calls = httpx.get(f"{base}/_calls").json()["calls"]
```

Rust (`reqwest`):

```rust
let base = "http://127.0.0.1:8080";
let client = reqwest::Client::new();
client.post(format!("{base}/_control")).json(&serde_json::json!({"fault": "none", "clearCalls": true})).send().await?;
let calls: serde_json::Value = client.get(format!("{base}/_calls")).send().await?.json().await?;
```

Go (`net/http`):

```go
base := "http://127.0.0.1:8080"
resp, err := http.Post(base+"/verify", "application/json", bytes.NewReader(body))
if err != nil { t.Fatal(err) }
defer resp.Body.Close()
calls, err := http.Get(base + "/_calls")
```

JVM (Java `HttpClient`):

```java
HttpRequest request = HttpRequest.newBuilder(URI.create("http://127.0.0.1:8080/_calls")).GET().build();
HttpResponse<String> response = HttpClient.newHttpClient().send(request, HttpResponse.BodyHandlers.ofString());
```

.NET (`HttpClient`):

```csharp
using var client = new HttpClient();
var calls = await client.GetStringAsync("http://127.0.0.1:8080/_calls");
```

The request bodies are the decoded x402 `PAYMENT-SIGNATURE` payload and its
matching `PaymentRequirements`, as sent to a real facilitator. See
`packages/server/src/facilitator.ts` for how Tollway builds them.
