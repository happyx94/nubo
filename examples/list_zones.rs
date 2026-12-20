//! List every zone the token can see.
//!
//! ```sh
//! CLOUDFLARE_API_TOKEN=... cargo run --example list_zones
//! ```

use futures_util::TryStreamExt;
use nubo::{Client, zones::ListZones};

#[tokio::main]
async fn main() -> nubo::Result<()> {
    let client = Client::from_env()?;
    let mut zones = client.zones().stream(ListZones::default());
    while let Some(zone) = zones.try_next().await? {
        println!("{}\t{}\t{:?}", zone.id, zone.name, zone.status);
    }
    Ok(())
}
