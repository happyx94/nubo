//! Write, read and delete a Workers KV value.
//!
//! ```sh
//! CLOUDFLARE_API_TOKEN=... cargo run --example kv_roundtrip -- <account id> <namespace id>
//! ```

use nubo::{Client, kv::PutOptions};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(account), Some(ns)) = (args.next(), args.next()) else {
        eprintln!("usage: kv_roundtrip <account id> <namespace id>");
        std::process::exit(2);
    };
    let client = Client::from_env()?;
    let kv = client.kv(account);

    kv.put(
        &ns,
        "greeting",
        "hello",
        &PutOptions::default().expiration_ttl(300),
    )
    .await?;
    println!("read back: {:?}", kv.get_text(&ns, "greeting").await?);
    kv.delete(&ns, "greeting").await?;
    println!("after delete: {:?}", kv.get_text(&ns, "greeting").await?);
    Ok(())
}
