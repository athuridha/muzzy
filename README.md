# Muzzy

**Main di satu PC, urus siaran dari PC lain.** Muzzy mengirim gambar dan audio lewat Wi-Fi atau LAN tanpa capture card. Lo juga bisa pakai satu mouse dan keyboard untuk mengontrol beberapa PC, seperti pindah antar-monitor.

![Demo Muzzy menambah Layar 03 dan menyeretnya ke bawah Layar 02](docs/muzzy-demo.gif)

Di demo ini, Layar 03 ditambahkan lalu diseret ke bawah Layar 02. Susun layar sesuai posisi perangkat di meja.

## Mulai pakai

Jalankan installer Windows x64, lalu buka **Muzzy** dari menu Start. Hubungkan perangkat ke Wi-Fi atau LAN yang sama.

### Pakai satu mouse dan keyboard

1. Di perangkat utama, buka **Kelola sesi**. Perangkat ini menempati **Layar 01**.
2. Klik **Tambah layar** untuk setiap perangkat, lalu seret kartu layar ke posisi yang diinginkan. Muzzy mendukung hingga **16 perangkat** dalam satu sesi.
3. Klik **Siapkan pairing**. Di perangkat lain, buka **Gabung sesi**, isi IP pengelola, nomor slot, dan kode pairing, lalu klik **Hubungkan**.
4. Saat indikator layar menyala hijau, geser kursor melewati tepi layar menuju perangkat berikutnya. Tekan **Ctrl+Alt+F12** kapan saja untuk mengakhiri kontrol.

### Kirim gameplay ke PC streaming

1. Di PC game, buka **Streaming**. Masukkan IP PC penerima, pilih **Pola tes + nada**, lalu klik **Salin URL**.
2. Tambahkan sumber SRT di aplikasi streaming pada PC penerima. Kalau pakai OBS, tambahkan **Media Source**, matikan **Local File**, tempel URL ke **Input**, dan isi **Input Format** dengan `mpegts`.
3. Kembali ke Muzzy dan klik **Mulai kirim**. Setelah gambar dan audio tes muncul, hentikan tes, pilih **Layar utama** atau **Jendela game**, lalu mulai lagi.
4. Dari PC penerima, jalankan siaran ke platform pilihan lo. Gunakan profil **Hemat** jika streaming tersendat di Wi-Fi.

Untuk game yang mengunci kursor saat fullscreen, coba mode **Borderless** atau **Windowed** agar kursor bisa pindah layar.

## Kontributor

[@athuridha](https://github.com/athuridha)
