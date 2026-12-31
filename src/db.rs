use chrono::{FixedOffset, NaiveDate, Utc};
use sqlx::mysql::{MySqlConnectOptions, MySqlPool, MySqlPoolOptions};
use sqlx::Executor;

/// Asia/Jakarta (WIB), sama seperti config/app.php
pub fn hari_ini() -> NaiveDate {
    Utc::now().with_timezone(&FixedOffset::east_opt(7 * 3600).unwrap()).date_naive()
}

/// Membuat database dan tabel bila belum ada (pengganti `php artisan migrate`)
pub async fn siapkan(url: &str) -> Result<MySqlPool, Box<dyn std::error::Error>> {
    let opsi: MySqlConnectOptions = url.parse()?;
    let nama = url.rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("").to_string();
    if nama.is_empty() || !nama.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Nama database di DATABASE_URL hanya boleh huruf, angka, dan garis bawah".into());
    }
    let buat = |o: MySqlConnectOptions| {
        MySqlPoolOptions::new()
            .max_connections(10)
            .after_connect(|c, _| Box::pin(async move { c.execute("SET time_zone = '+07:00'").await.map(|_| ()) }))
            .connect_with(o)
    };
    // Coba langsung; kalau database belum ada, buat dulu
    let pool = match buat(opsi.clone()).await {
        Ok(p) => p,
        Err(_) => {
            let server: MySqlConnectOptions = url[..url.rfind('/').unwrap()].parse()?;
            let awal = buat(server).await?;
            awal.execute(sqlx::raw_sql(&format!("CREATE DATABASE IF NOT EXISTS `{nama}` CHARACTER SET utf8mb4"))).await?;
            buat(opsi).await?
        }
    };
    for sql in include_str!("../schema.sql").split(';') {
        pool.execute(sqlx::raw_sql(sql)).await?;
    }
    Ok(pool)
}

/// Pengganti DatabaseSeeder.php, aman dijalankan berkali-kali
pub async fn seed(db: &MySqlPool) -> Result<(), Box<dyn std::error::Error>> {
    for (nama, user, sandi) in [("Administrator", "admin", "admin123"), ("Kasir Satu", "kasir", "kasir123")] {
        sqlx::query("INSERT INTO users (name,username,email,password,role,created_at,updated_at) SELECT ?,?,?,?,?,NOW(),NOW() FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM users WHERE username=?)")
            .bind(nama).bind(user).bind(format!("{user}@berkah.test")).bind(bcrypt::hash(sandi, 12)?).bind(user).bind(user)
            .execute(db).await?;
    }
    let produk: [(&str, &str, &str, &str, i64, i64, i64, i64, &str, i64, i64); 4] = [
        ("Beras", "BRS-01", "Beras Rojolele", "sak 5kg", 62000, 70000, 200, 40, "sak 25kg", 5, 340000),
        ("Minyak", "MYK-01", "Minyak Sania 2L", "pouch", 33000, 36000, 240, 48, "dus", 12, 420000),
        ("Gula", "GLA-01", "Gula Pasir", "kg", 15500, 17000, 500, 100, "karung 50kg", 50, 830000),
        ("Tepung", "TPG-01", "Tepung Terigu", "bungkus", 10000, 11500, 30, 36, "dus", 12, 132000),
    ];
    for (kat, sku, nama, sat, pokok, harga, stok, min, besar, isi, hbesar) in produk {
        sqlx::query("INSERT IGNORE INTO product_categories (nama_kategori,created_at,updated_at) VALUES (?,NOW(),NOW())").bind(kat).execute(db).await?;
        let r = sqlx::query("INSERT IGNORE INTO products (category_id,kode_sku,nama_produk,satuan,harga_pokok,harga_grosir,stok_gudang,stok_minimum,satuan_besar,isi_besar,harga_besar,created_at,updated_at) SELECT id,?,?,?,?,?,?,?,?,?,?,NOW(),NOW() FROM product_categories WHERE nama_kategori=?")
            .bind(sku).bind(nama).bind(sat).bind(pokok).bind(harga).bind(stok).bind(min).bind(besar).bind(isi).bind(hbesar).bind(kat)
            .execute(db).await?;
        if r.rows_affected() == 1 {
            sqlx::query("INSERT INTO stock_movements (product_id,jumlah,stok_akhir,keterangan,user_id,created_at,updated_at) SELECT ?,?,?,'Stok awal',id,NOW(),NOW() FROM users WHERE username='admin'")
                .bind(r.last_insert_id()).bind(stok).bind(stok).execute(db).await?;
        }
    }
    for (nama, plafon) in [("Warung Bu Sari", 5_000_000i64), ("Toko Maju Jaya", 10_000_000), ("Kios Pak Andi", 2_000_000)] {
        sqlx::query("INSERT INTO customers (nama_toko,plafon_kredit,created_at,updated_at) SELECT ?,?,NOW(),NOW() FROM DUAL WHERE NOT EXISTS (SELECT 1 FROM customers WHERE nama_toko=?)")
            .bind(nama).bind(plafon).bind(nama).execute(db).await?;
    }
    Ok(())
}
