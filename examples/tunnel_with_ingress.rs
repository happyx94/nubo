//! Create a remotely managed tunnel, route a hostname to a local service and
//! print the connector token.
//!
//! ```sh
//! CLOUDFLARE_API_TOKEN=... cargo run --example tunnel_with_ingress -- <account id> app.example.com
//! ```

use nubo::{
    Client,
    tunnels::{CreateTunnel, IngressRule, TunnelConfig},
};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (Some(account), Some(hostname)) = (args.next(), args.next()) else {
        eprintln!("usage: tunnel_with_ingress <account id> <hostname>");
        std::process::exit(2);
    };
    let client = Client::from_env()?;
    let tunnels = client.tunnels(account);

    let tunnel = tunnels
        .create(&CreateTunnel::new("example-tunnel").remotely_managed())
        .await?;
    let config = TunnelConfig::new(vec![
        IngressRule::new(hostname, "http://localhost:8080"),
        IngressRule::catch_all("http_status:404"),
    ]);
    let saved = tunnels.put_configuration(&tunnel.id, &config).await?;
    println!("tunnel {} config version {:?}", tunnel.id, saved.version);

    let token = tunnels.token(&tunnel.id).await?;
    println!("run: cloudflared tunnel run --token {}", token.expose());
    Ok(())
}
