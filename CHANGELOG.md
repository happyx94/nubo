# Changelog

## 0.1.0

First release.

- Client with API token or legacy email + Global API Key auth, 429 retry with `Retry-After`, rustls (default) or native-tls.
- Errors carry the API's `errors[]` entries and codes.
- Page and cursor pagination as streams or collected `Vec`s.
- Accounts, zones, DNS records, Workers KV, Workers scripts (basic), Tunnels, Access apps and policies.
