# Interop command contract

Each Tollway SDK ships one small test command, so CI can run any client against any gate. `scripts/interop/run-matrix.sh` runs every pair. This is a test interface, not a product.

Commands write JSON to standard output, one object per line. Logs go to standard error. The exit code is 0 on success and non-zero on any failure.

## `serve --facilitator <url>`

Starts a gate on a free port of 127.0.0.1 and runs until it is stopped. It settles through the x402 facilitator at `<url>`.

| Route | Payment | Reply |
| --- | --- | --- |
| `GET /quote` | x402 on `stellar:testnet` | `{"quote":"ok"}` |
| `POST /infer` | the same, bound to the request body | `{"sha256":"<hex digest of the body>"}` |

The first line it prints is `{"url", "keyId", "publicKey"}`: its base URL, and the Ed25519 key that signs its receipts (`publicKey` is the base64url key, the JWK `x`). After that it prints `{"receipt": <signed receipt>}` for each paid request it serves.

## `pay --url <url> --key-id <id> --public-key <key> [--method <method>] [--body <text>]`

Pays for one request and verifies the receipt with the given key. `--method` defaults to `GET`. The runner passes every option as `--name=value`, because a base64url key can start with `-` and a parser reads `--public-key -abc` as two flags. A client must accept the `--name=value` form. It prints `{"status", "body", "receipt"}`, where `body` is the response text. It fails if no payment was made or the receipt does not verify.

## The mock payment

The facilitator does not read Stellar transactions. A client sends `interop:<payer address>:<unique nonce>` as the payload's `transaction`, in place of a signed transaction. Everything else goes through the SDK's own code: reading the challenge, encoding headers, retrying and checking the receipt. The gate must skip its local check of the transaction.

## What each pair must show

- Three requests are paid: `/quote`, and `/infer` with two different bodies.
- The client and the gate report the same receipt for each request.
- The two `/infer` receipts name different resources, so each is bound to its body.
- The facilitator settles exactly three payments.

## Add a language

Add one line to `tests/interop/languages.txt`: the SDK's name, then the command that takes `serve` and `pay`.
