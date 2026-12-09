#[path = "../relay/protocol.rs"]
mod protocol;
#[path = "../relay/server.rs"]
mod server;

fn main() -> std::io::Result<()> {
    let bind = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "127.0.0.1:8765".into());
    let listener = std::net::TcpListener::bind(&bind)?;
    eprintln!(
        "Muzzy relay backend listening on {}",
        listener.local_addr()?
    );
    server::run(listener, || false)
}
