//! Runs the server of the recorded cases on its usual port: `cargo run --example parity-server`.

#[path = "../tests/support/server.rs"]
mod server;

fn main() -> std::io::Result<()> {
    server::serve(std::net::TcpListener::bind("127.0.0.1:48099")?);
    Ok(())
}
