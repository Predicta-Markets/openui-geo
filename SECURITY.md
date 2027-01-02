# Security policy

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use a
[private report on this repository](https://github.com/Predicta-Markets/openui-geo/security/advisories/new) instead.
Say what you found, which version it affects (`@levdex/openui-geo` and the `geo-server` image share one version) and
how to reproduce it.

## Supported versions

Fixes go into the latest release. The package and the server image are released together
([versioning](docs/versioning.md)).

## What to expect from geo-server

How geo-server guards model-written SQL, tokens, storage and outbound requests is described in
[security](docs/security.md). A way around any of those guards is a vulnerability: report it as above.
