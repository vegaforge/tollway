# WASM receipt verifier

`tollway-verify-wasm` exposes Tollway receipt, key-set, and receipt-log verification to browsers and edge runtimes through WebAssembly.

## Build

```sh
cd sdks/rust/crates/tollway-verify-wasm
wasm-pack build --target web --out-dir pkg-web
wasm-pack build --target bundler --out-dir pkg-bundler
```

The release profile keeps size optimization enabled (`wasm-opt -Oz`).

## JSON API

All functions accept one JSON string and return one JSON string.

### `verifyReceipt`

Input:

```json
{
  "receipt": { "receipt": { "...": "..." }, "signature": { "...": "..." } },
  "keys": { "<keyId>": "<base64url-ed25519-public-key>" },
  "now": "2026-12-18T12:00:00Z"
}
```

Output on success:

```json
{ "valid": true, "receipt": { "...": "..." } }
```

### `verifyKeySet`

Pass a key-set document to validate it, or include `receipt`/`signed` to verify a receipt against the key set.

### `verifyLog`

Input:

```json
{
  "entries": [],
  "keys": { "<keyId>": "<public-key>" },
  "checkpoint": { "checkpoint": { "...": "..." }, "signature": { "...": "..." } },
  "logId": "receipts-eu-1"
}
```

Output reports the first failure with `kind` and `seq` when invalid.

## Browser example

```html
<script type="module">
  import init, { verifyReceipt } from './pkg-web/tollway_verify_wasm.js';

  await init();
  const result = JSON.parse(verifyReceipt(JSON.stringify({
    receipt,
    keys,
    now: new Date().toISOString(),
  })));
  console.log(result);
</script>
```

## Notes

- Verification does not use `unsafe` or `getrandom`.
- The Node differential test compares WASM output with Tollway conformance vectors.
- npm publishing is a maintainer step; this package is prepared but not published by CI.
