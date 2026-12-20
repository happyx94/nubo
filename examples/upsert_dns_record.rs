//! Create or replace an A record.
//!
//! ```sh
//! CLOUDFLARE_API_TOKEN=... cargo run --example upsert_dns_record -- example.com www.example.com 192.0.2.10
//! ```

use std::net::Ipv4Addr;

use nubo::{Client, dns::DnsRecordParams};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(zone_name), Some(name), Some(ip)) = (args.next(), args.next(), args.next()) else {
        eprintln!("usage: upsert_dns_record <zone> <record name> <ipv4>");
        std::process::exit(2);
    };
    let ip: Ipv4Addr = ip.parse()?;

    let client = Client::from_env()?;
    let zone = client
        .zones()
        .find_by_name(&zone_name)
        .await?
        .ok_or("zone not found")?;

    let record = DnsRecordParams::a(name, ip)
        .proxied(true)
        .ttl(nubo::dns::TTL_AUTO)
        .comment("set by upsert_dns_record example");
    let saved = client.dns(&zone.id).upsert(&record).await?;
    println!("{} {} -> {:?}", saved.id, saved.name, saved.content);
    Ok(())
}
