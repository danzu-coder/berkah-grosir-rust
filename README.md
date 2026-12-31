# Berkah Grosir (versi Rust)

Konversi dari Laravel ke Rust: Axum (web), SQLx (MySQL), MiniJinja (tampilan).

## 1. Install (Windows, cukup sekali)
1. Buka https://rustup.rs, unduh `rustup-init.exe`, lalu jalankan.
2. Jika diminta memasang **Visual Studio C++ Build Tools**, setujui.
   Kalau memasang manual, centang **Desktop development with C++**.
3. Di menu installer Rust, pilih pilihan standar (tekan Enter).
4. **Tutup lalu buka lagi** terminal, kemudian cek:
   ```
   rustc --version
   cargo --version
   ```
5. Siapkan MySQL: pakai Laragon atau XAMPP, lalu **Start** MySQL.

Linux/macOS: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`

PHP dan Composer tidak dibutuhkan.

## 2. Menjalankan
Buka terminal di folder `berkah-grosir-rust`:
```
copy .env.example .env      (Linux/macOS: cp .env.example .env)
cargo run -- seed           (membuat database, tabel, akun, data contoh)
cargo run                   (menjalankan website)
```
Buka http://127.0.0.1:8000. Berhenti dengan `Ctrl+C`.

Build pertama butuh internet dan bisa beberapa menit. Berikutnya jauh lebih cepat.

| Role | Username | Password |
|---|---|---|
| Admin | admin | admin123 |
| Kasir | kasir | kasir123 |

Ganti password ini sebelum dipakai sungguhan.

## Memakai data Laravel yang lama
Backup database dulu. Lalu isi nama database lama di `DATABASE_URL` pada `.env`
dan langsung `cargo run` (tanpa seed). Struktur tabel dan hash password-nya sama.

## Kalau error
| Pesan | Penyebab / solusi |
|---|---|
| `cargo` tidak dikenali | Buka ulang terminal setelah install |
| `linker link.exe not found` | C++ Build Tools belum terpasang |
| Connection refused | MySQL belum di-Start |
| Access denied | Sesuaikan user/password di `DATABASE_URL` |
| Address already in use | Ganti `APP_ADDR`, misalnya `127.0.0.1:8080` |

## Padanan file
| Laravel | Rust |
|---|---|
| routes/web.php | src/main.rs |
| AuthController, middleware | src/web.rs |
| InvoiceController | src/faktur.rs |
| ReportController | src/laporan.rs |
| MasterController | src/master.rs |
| migrations, seeder | schema.sql, src/db.rs |
| resources/views | templates/ |

## Perbedaan dari versi Laravel
- Sesi login disimpan di memori, jadi setelah server dimatikan harus login lagi.
- Beberapa pesan validasi dan halaman "terlalu banyak percobaan" lebih sederhana.
- Tes PHPUnit, halaman `welcome` bawaan, dan `/up` tidak ikut dikonversi.
- Untuk dipakai lewat internet, pasang di belakang HTTPS dan tambahkan flag `Secure` pada cookie.
- Perubahan file di `templates/` berlaku setelah `cargo run` ulang.

Untuk membuat file .exe: `cargo build --release`, hasilnya di `target/release/`.
Jalankan exe tersebut dari folder yang berisi `.env`.
