# Python MCP paid tools

- Added `tollway.mcp` helpers for Python MCP integrations:
  - `paid_tool` server wrapper that returns x402-style payment-required results, verifies payments before tool execution, settles after successful tool execution, and attaches settlement/receipt metadata.
  - `create_tollway_mcp_client` helper that detects payment-required tool results, obtains a payment via callback, retries the tool call with `x402/payment` metadata, and surfaces the returned receipt.
- Added MCP examples under `sdks/python/examples/` and a focused unit test for the wrapper.

Closes #426
