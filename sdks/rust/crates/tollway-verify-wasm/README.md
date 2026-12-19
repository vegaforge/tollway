# tollway-verify-wasm

WebAssembly bindings for Tollway receipt, key-set, and receipt-log verification.

## Functions

- `verifyReceipt(inputJson)` verifies a signed receipt against a key set JSON input.
- `verifyKeySet(inputJson)` validates a key-set document or verifies a receipt when a signed receipt is included.
- `verifyLog(inputJson)` verifies a hash-chained receipt log and optional checkpoint.

All functions take a JSON string and return a JSON string.

## Build

```sh
wasm-pack build --target web --out-dir pkg-web
wasm-pack build --target bundler --out-dir pkg-bundler
```

## Size budget

Release `wasm-pack` artifacts should stay under 256 KiB for the generated `.wasm` file per target.
Check with:

```sh
node ./scripts/check-size.mjs pkg-web
node ./scripts/check-size.mjs pkg-bundler
```

## Node differential test

The Node test runs every conformance vector through the TS verifier and this WASM verifier and compares the result.
