# nubo

Async Rust client for the Cloudflare® API.

nubo by Lu Labs, maintained by [@happyx94](https://github.com/happyx94).

Unofficial. Not affiliated with Cloudflare.

[![CI](https://github.com/happyx94/nubo/actions/workflows/ci.yml/badge.svg)](https://github.com/happyx94/nubo/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/nubo.svg)](https://crates.io/crates/nubo)
[![docs.rs](https://docs.rs/nubo/badge.svg)](https://docs.rs/nubo)

Typed, hand-written client for the parts of the API most people script:
zones, DNS, Workers KV, Tunnels and Access. Built on reqwest and tokio,
rustls by default.

## Install

```toml
[dependencies]
nubo = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Use `default-features = false, features = ["native-tls"]` for the platform TLS
library instead of rustls. MSRV is Rust 1.85.

## Usage

```rust
use futures_util::TryStreamExt;
use nubo::{Client, dns::DnsRecordParams, zones::ListZones};

#[tokio::main]
async fn main() -> nubo::Result<()> {
    // CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL + CLOUDFLARE_API_KEY
    let client = Client::from_env()?;

    // every zone, pages fetched as you go
    let mut zones = client.zones().stream(ListZones::default());
    while let Some(zone) = zones.try_next().await? {
        println!("{} {}", zone.id, zone.name);
    }

    // create or replace an A record
    let zone = client.zones().find_by_name("example.com").await?.unwrap();
    let rec = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap())
        .proxied(true)
        .comment("web frontend")
        .tags(["env:prod"]);
    client.dns(&zone.id).upsert(&rec).await?;
    Ok(())
}
```

More in [examples/](examples): listing zones, upserting a record, a KV round
trip, and a tunnel with ingress rules.

### Errors

Failed calls return `nubo::Error`. API errors keep the `errors[]` array from
the response, so you can branch on codes:

```rust
match client.dns(&zone_id).create(&rec).await {
    Err(e) if e.has_code(81057) => { /* record already exists */ }
    Err(e) => return Err(e),
    Ok(created) => println!("{}", created.id),
}
```

### Rate limits

HTTP 429 is retried up to 3 times. The client waits for `Retry-After` (seconds
or HTTP date) or backs off from 1s, and gives up with `Error::RateLimited` if
the server asks for more than 60s. Change it with
`Client::builder().retry_policy(...)`. Multipart uploads (KV values with
metadata, Workers scripts) are not retried because the body cannot be replayed.

### Pagination

List calls come in three forms: `list(&params)` returns one `Page<T>`,
`stream(params)` returns a `Stream` that fetches pages lazily, and
`list_all(params)` collects everything into a `Vec`. Page-number endpoints stop
on `total_pages`, `total_count` or a short page; KV keys follow the cursor.

## What's covered

| Group | Calls |
|---|---|
| Auth | API token (Bearer), legacy email + Global API Key |
| Accounts | list, get |
| Zones | list (filters), get, find by name, create, delete |
| DNS records | list (name/content/type/proxied/tag/comment filters), get, create, update (PUT), patch, delete, upsert. Typed constructors for A, AAAA, CNAME, TXT, MX, NS, PTR, SRV, CAA; any other type through `DnsRecordParams::new` with `content` or `data` |
| Workers KV | namespaces list/get/create/rename/delete, keys list (cursor), value get/put/delete, put with expiration and metadata, metadata get, bulk put, bulk delete |
| Workers scripts | list, upload a single-file ES module (bindings as raw JSON), delete |
| Tunnels (`cfd_tunnel`) | list, get, create, delete, clean up connections, connector token, get/put remote configuration (ingress, originRequest, warp-routing) |
| Access | apps list/get/create/update/delete, reusable policies list/get/create/update/delete, app-scoped policies list/create/update/delete |

Unknown fields in responses are ignored, unknown enum values map to an
`Unknown` variant, and Access apps, Access policies and tunnel `originRequest`
keep unmodeled fields in an `extra` map so a get-then-update round trip does
not drop them. `Debug` output never shows API tokens, keys, tunnel secrets or
tunnel tokens.

## Not covered (yet)

Everything else: R2, D1, Pages, Queues, Workers routes and custom domains,
multi-file Workers uploads, Workers assets, DNS batch/import/export, firewall
and rulesets, load balancers, SSL/TLS settings, zone settings, user and token
management, Access groups/IdPs/service tokens, Gateway, WARP, analytics,
GraphQL. There is no blocking client.

`tools/endpoints.py` reads the public
[OpenAPI schema](https://github.com/cloudflare/api-schemas) and prints the
operations for a path pattern, or a Rust skeleton for a new endpoint group to
start from. PRs adding groups are welcome; please include wiremock tests like
the ones in `tests/`.

### Why not generate the whole thing?

The schema has about 2,600 paths and 4,100 operations, with deeply nested
`oneOf` types (DNS records alone are a union of 21 record shapes). Generated
Rust for that is hundreds of thousands of lines, slow to compile and awkward
to use. This crate types the common endpoints by hand and keeps a small
codegen script for growing the surface one group at a time.

## Migrating from the `cloudflare` crate

| `cloudflare` 0.14 | nubo |
|---|---|
| `async_api::Client::new(Credentials::UserAuthToken { token }, ClientConfig::default(), Environment::Production)` | `Client::new(token)` or `Client::from_env()` |
| `Credentials::UserAuthKey { email, key }` | `Client::builder().api_key(email, key).build()` |
| `client.request(&dns::ListDnsRecords { zone_identifier, params })` | `client.dns(zone_id).list(&params)` |
| `ApiSuccess { result, result_info, .. }` | methods return the result; lists return `Page<T>` with `items` and `info` |
| `DnsContent::A { content }` | `DnsRecordParams::a(name, addr)` |
| `ApiFailure::Error(status, ApiErrors)` | `Error::Api { status, errors, messages }`, plus `has_code`, `is_not_found` |
| features `default-tls` / `rustls-tls` | `rustls` (default) / `native-tls` |

`Credentials::Service` (origin CA service keys) and the blocking client have no
equivalent yet.

## Testing

```sh
cargo test
```

Tests run against a local wiremock server. The examples talk to the real API
and need `CLOUDFLARE_API_TOKEN`; they create and delete real resources, so
point them at a test account.

## License

Apache-2.0. See [LICENSE](LICENSE).

Cloudflare is a trademark of Cloudflare, Inc. This project is not endorsed by
or affiliated with Cloudflare, Inc.
