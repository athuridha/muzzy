# muzzy

Jalankan installer Windows x64 di setiap perangkat, lalu buka **Muzzy** dari menu Start. Jika memakai paket portabel, ekstrak ZIP dan buka `muzzy.exe`. Keduanya menyertakan FFmpeg di folder `media`. Di perangkat penerima video, gunakan aplikasi streaming yang bisa menerima SRT, seperti OBS.

## Susunan layar

1. Di perangkat yang mengelola tata letak, buka tab **Kelola sesi**. Perangkat ini menempati **Layar 01**.
2. Klik **Tambah layar** untuk menyiapkan slot. Seret kartu ke posisi fisiknya, atau klik kartu dan gunakan tombol panah. Menjatuhkan kartu ke slot terisi menukar posisi keduanya. Susunan tersimpan di profil Windows pengelola.
3. Klik **Siapkan pairing** untuk melihat alamat IP dan menyalin kode. Pada setiap perangkat lain, buka tab **Gabung sesi**, isi IP pengelola, nomor layar yang berbeda dan kode pairing yang sama, lalu klik **Hubungkan**.
4. Titik hijau pada kartu menandai perangkat yang terhubung. Geser kursor melewati tepi kiri, kanan, atas, atau bawah. muzzy memilih layar online terdekat pada baris atau kolom itu. Jika dua layar hanya bersentuhan secara diagonal, tata ulang kartu agar tersedia jalur.
5. Untuk keluar, klik **Putuskan kontrol** atau tekan **Ctrl+Alt+F12**. Mengakhiri sesi di pengelola memutus semua peserta.

Grid 4×4 menampung 16 perangkat termasuk pengelola. Setiap slot mewakili layar utama satu perangkat Windows. Game fullscreen yang mengunci mouse bisa memerlukan mode berjendela untuk berpindah layar. Gunakan versi 0.3 pada semua perangkat dalam sesi.

## Kirim gameplay lewat SRT

Muzzy mengirim audio dan video ke perangkat penerima di jaringan lokal. Aplikasi di perangkat penerima meneruskan siaran ke platform pilihan lo. Berikut cara memasang input SRT di OBS.

1. Di pengirim, buka **Streaming**. Isi IP penerima dan pilih **Pola tes + nada**, lalu klik **Salin URL**.
2. Di penerima, tambahkan **Media Source** di OBS. Matikan **Local File**, tempel URL tadi ke **Input**, dan isi **Input Format** dengan `mpegts`.
3. Di pengirim, klik **Mulai kirim**. Ketika pola tes dan meter audio muncul di OBS, klik **Hentikan kirim**. Pilih **Layar utama** atau **Jendela game**, lalu mulai kirim lagi. Buka **Pengaturan lanjutan** untuk mengubah port, memilih encoder, atau menyertakan kursor di video.
4. Jalankan webcam, mic, overlay, dan siaran dari OBS di penerima. [Referensi SRT OBS](https://obsproject.com/kb/srt-protocol-streaming-guide)

Capture layar bisa ikut menampilkan notifikasi. Capture jendela paling cocok untuk game **Borderless** atau **Windowed** yang bisa ditangkap Windows. Audio berisi semua yang diputar lewat perangkat output yang dipilih. Video SRT dipakai pada jaringan lokal tepercaya.

| Profil | Resolusi | Bitrate video | Buffer SRT |
| --- | --- | --- | --- |
| Hemat | 720p30 | 2,5 Mbps | 350 ms |
| Wi-Fi | 720p60 | 4,5 Mbps | 250 ms |
| LAN | 1080p60 | 8,5 Mbps | 120 ms |

Buffer SRT hanya satu bagian dari total delay preview. Untuk main, lihat layar game di pengirim. Jika Wi-Fi patah-patah, coba profil **Hemat**. Saat mengubah profil, salin lagi URL ke OBS. Encoder **Otomatis** mencoba hardware yang tersedia sebelum x264.

## Jaringan

Gunakan jaringan lokal yang sama. Pengelola menerima pairing terenkripsi pada TCP 9861. OBS menerima video pada port UDP yang dipilih di halaman Streaming, default 9000.

## Build Rust

```powershell
cargo build --release --locked --bin muzzy-gui
cargo test --release --locked --lib
```

Hasil GUI ada di `target\release\muzzy-gui.exe`. Taruh FFmpeg dengan dukungan SRT di `media\ffmpeg.exe` di samping executable atau gunakan FFmpeg di PATH. Untuk CLI, build dengan `cargo build --release --locked --no-default-features --bin muzzy`.

## Komponen media

Installer menyertakan FFmpeg 9.0.3 yang dibangun untuk capture Windows dan streaming SRT. Informasi build, lisensi, dan referensi kode sumber ada di folder `media`. Konfigurasi FFmpeg ada di `installer/build-ffmpeg.sh` dan konfigurasi installer ada di `installer/muzzy.iss`.
