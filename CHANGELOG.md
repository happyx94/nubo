# Changelog

## 0.1.1

- Fix a panic when a 429 carries a `Retry-After` delay too large for `Duration`, such as `99999999999999999999999` or `1e30`. The delay now becomes `Duration::MAX`, so with the default retry policy the client returns `Error::RateLimited` instead of panicking. `retry_after` can therefore be `Duration::MAX`; use `checked_add` before adding it to an `Instant` or `SystemTime`.

## 0.1.0

First release.

- Client with API token or legacy email + Global API Key auth, 429 retry with `Retry-After`, rustls (default) or native-tls.
- Errors carry the API's `errors[]` entries and codes.
- Page and cursor pagination as streams or collected `Vec`s.
- Accounts, zones, DNS records, Workers KV, Workers scripts (basic), Tunnels, Access apps and policies.
