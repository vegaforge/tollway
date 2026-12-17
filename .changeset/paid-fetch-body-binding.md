---
"@vegaforge/tollway-client": patch
---

Accept the receipt of a route that binds the request body.

`createPaidFetch` expected the receipt to name the plain URL, so on a `bindBody` route it paid and then rejected a valid receipt with `receipt-offer-mismatch`. It now binds the body into the offer, and refuses a 402 made out for a different body before paying.
