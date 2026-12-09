# Build Muzzy for Windows x64

Run these commands in PowerShell from the repository root.

```powershell
cargo build --release --locked --bin muzzy-gui
cargo test --release --locked --lib
```

The desktop app builds to `target/release/muzzy-gui.exe`. Place an FFmpeg build with SRT support at `media/ffmpeg.exe` next to the executable. To build the CLI, run `cargo build --release --locked --no-default-features --bin muzzy`.

## Installer

See the [FFmpeg build notes](../installer/FFmpeg.txt) for the dependencies needed by the [minimal FFmpeg build script](../installer/build-ffmpeg.sh). Create a staging folder with the desktop executable renamed to `muzzy.exe`, `media/ffmpeg.exe`, and the media component's license and build information. Compile `installer/muzzy.iss` with Inno Setup and pass `/DPayloadDir=<staging folder>` to select that folder.

## Host a relay

Run the relay on a machine both PCs can reach. It has no media or desktop dependencies. Build it with `cargo build --release --locked --bin muzzy-relay` on Windows or compile it directly with Rust on your server.

```sh
rustc --edition=2024 -O src/bin/muzzy-relay.rs -o muzzy-relay
./muzzy-relay 127.0.0.1:8765
```

Keep the backend on loopback and put a TCP TLS terminator in front of it. Use a certificate trusted by Windows for the relay hostname. Here is an HAProxy example for a dedicated listener.

```haproxy
defaults
    mode tcp
    timeout connect 5s
    timeout client 120s
    timeout server 120s

frontend muzzy_tls
    bind *:443 ssl crt /etc/haproxy/certs/relay.example.com.pem
    default_backend muzzy_backend

backend muzzy_backend
    server relay 127.0.0.1:8765
```

For a private trial, restrict access to the two test networks at the TLS listener. On each PC, launch the test build from PowerShell with the same endpoint.

```powershell
$env:MUZZY_RELAY = 'relay.example.com:443'
.\target\release\muzzy-gui.exe
```

Follow the [Live Monitor relay steps](guide.md#try-live-monitor-through-a-relay) to pair. The relay receives temporary routing identifiers and forwards the end-to-end encrypted preview.
