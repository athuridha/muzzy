# Build Muzzy untuk Windows x64

Dari direktori repo, jalankan perintah ini di PowerShell.

```powershell
cargo build --release --locked --bin muzzy-gui
cargo test --release --locked --lib
```

Executable GUI ada di `target/release/muzzy-gui.exe`. Taruh FFmpeg dengan dukungan SRT di `media/ffmpeg.exe` di samping executable. Untuk build CLI, gunakan `cargo build --release --locked --no-default-features --bin muzzy`.

## Installer

[Panduan FFmpeg](../installer/FFmpeg.txt) menjelaskan dependensi untuk [skrip build FFmpeg minimal](../installer/build-ffmpeg.sh). Siapkan folder paket berisi `muzzy.exe` dari build GUI, `media/ffmpeg.exe`, serta lisensi dan informasi build media. Kompilasi `installer/muzzy.iss` dengan Inno Setup. Gunakan `/DPayloadDir=<folder paket>` untuk menunjuk folder tersebut.
