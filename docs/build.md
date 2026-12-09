# Build Muzzy for Windows x64

Run these commands in PowerShell from the repository root.

```powershell
cargo build --release --locked --bin muzzy-gui
cargo test --release --locked --lib
```

The desktop app builds to `target/release/muzzy-gui.exe`. Place an FFmpeg build with SRT support at `media/ffmpeg.exe` next to the executable. To build the CLI, run `cargo build --release --locked --no-default-features --bin muzzy`.

## Installer

See the [FFmpeg build notes](../installer/FFmpeg.txt) for the dependencies needed by the [minimal FFmpeg build script](../installer/build-ffmpeg.sh). Create a staging folder with the desktop executable renamed to `muzzy.exe`, `media/ffmpeg.exe`, and the media component's license and build information. Compile `installer/muzzy.iss` with Inno Setup and pass `/DPayloadDir=<staging folder>` to select that folder.
