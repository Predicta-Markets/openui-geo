---
"@predicta-markets/openui-geo": minor
---

Add a contract version check. The package now knows the contract version it expects: its own version's major.minor, derived from `package.json` at build time. `GeoProvider` reads `GET /v1/version` once per endpoint, and when the server's `contract_version` differs in major.minor it logs one `console.warn` and exposes the mismatch through the new `useContractMismatch()` hook. The new `ContractVersionNotice` component shows that mismatch on the page and renders nothing when the versions match. A failed or unauthorized `/v1/version` call is silent. `CONTRACT_VERSION` and `checkContractVersion()` are exported from `@predicta-markets/openui-geo/core`, and `GeoClient` gains `getVersion()`.
