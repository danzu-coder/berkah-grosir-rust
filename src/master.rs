//! Pengganti MasterController.php (produk, kategori, pelanggan, user)
use crate::web::*;
use axum::{extract::{Form, Path, Query, State}, response::Response, Extension};
use minijinja::context;
use serde::Serialize;
use sqlx::Row;
use std::collections::HashMap;

#[derive(Serialize)]
struct Kolom {
    nama: &'static str,
    label: &'static str,
    #[serde(skip)]
    aturan: &'static str,
}

fn konfigurasi(tipe: &str) -> Result<(&'static str, Vec<Kolom>), Galat> {
    let k = |nama, label, aturan| Kolom { nama, label, aturan };
    Ok(match tipe {
        "kategori" => ("product_categories", vec![k("nama_kategori", "Nama kategori", "wajib|maks:100|unik")]),
        "pelanggan" => ("customers", vec![
            k("nama_toko", "Nama toko", "wajib|maks:100"), k("nama_pemilik", "Pemilik", "maks:100"),
            k("no_hp", "No. HP", "maks:20"), k("alamat", "Alamat", "maks:200"),
            k("plafon_kredit", "Plafon kredit", "wajib|angka:0:1000000000000")]),
        "produk" => ("products", vec![
            k("category_id", "Kategori", "wajib|kategori"), k("kode_sku", "SKU", "wajib|maks:30|unik"),
            k("nama_produk", "Nama produk", "wajib|maks:100"), k("satuan", "Satuan dasar (ecer)", "wajib|maks:30"),
            k("harga_pokok", "Harga pokok per satuan dasar", "wajib|angka:0:1000000000000"),
            k("harga_grosir", "Harga ecer (per satuan dasar)", "wajib|angka:0:1000000000000"),
            k("stok_gudang", "Stok (satuan dasar)", "wajib|angka:0:1000000"),
            k("stok_minimum", "Stok minimum", "wajib|angka:0:1000000"),
            k("satuan_besar", "Satuan besar", "maks:30"),
            k("isi_besar", "Isi satuan besar", "angka:2:1000000"),
            k("harga_besar", "Harga grosir / (satuan besar)", "angka:0:1000000000000")]),
        "user" => ("users", vec![
            k("name", "Nama lengkap", "wajib|maks:100"), k("username", "Username", "wajib|maks:50|alfa|unik"),
            k("email", "Email", "wajib|maks:100|email|unik"), k("role", "Role", "wajib|role"),
            k("password", "Password", "sandi")]),
        _ => return Err(Galat::tidak_ada()),
    })
}

type Baris = HashMap<String, Option<String>>;

async fn ambil_baris(st: &AppState, tabel: &str, kolom: &[Kolom]) -> Result<Vec<Baris>, Galat> {
    let nama: Vec<&str> = kolom.iter().map(|k| k.nama).filter(|n| *n != "password").collect();
    let pilih: Vec<String> = nama.iter().map(|n| format!("CAST({n} AS CHAR) {n}")).collect();
    let sql = format!("SELECT CAST(id AS CHAR) id, {} FROM {tabel} t ORDER BY t.id", pilih.join(", "));
    let mut hasil = vec![];
    for r in sqlx::query(&sql).fetch_all(&st.db).await? {
        let mut b = Baris::new();
        for n in nama.iter().copied().chain(["id"]) {
            b.insert(n.to_string(), r.try_get::<Option<String>, _>(n)?);
        }
        hasil.push(b);
    }
    Ok(hasil)
}

pub async fn index(
    State(st): State<AppState>,
    Extension(sid): Extension<Sid>,
    Admin(user): Admin,
    Path(tipe): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Galat> {
    let (tabel, kolom) = konfigurasi(&tipe)?;
    let rows = ambil_baris(&st, tabel, &kolom).await?;
    let edit = match q.get("edit") {
        Some(id) => Some(rows.iter().find(|r| r["id"].as_deref() == Some(id)).ok_or_else(Galat::tidak_ada)?.clone()),
        None => None,
    };
    let categories: Vec<(String, String)> = sqlx::query_as("SELECT CAST(id AS CHAR), nama_kategori FROM product_categories ORDER BY id").fetch_all(&st.db).await?;
    let nama_kategori: HashMap<_, _> = categories.iter().cloned().collect();
    st.render(&sid, Some(&user), &format!("master/{tipe}"), "master.html", context! {
        tipe => tipe, kolom => kolom, rows => rows, edit => edit, categories => categories, nama_kategori => nama_kategori
    })
}

async fn validasi(st: &AppState, tabel: &str, kolom: &[Kolom], data: &Data, id: Option<i64>) -> Result<Vec<String>, Galat> {
    let mut e = vec![];
    for k in kolom {
        let nilai = if k.nama == "password" {
            data.iter().find(|(n, _)| n == "password").map(|(_, v)| v.as_str()).filter(|v| !v.is_empty())
        } else {
            isi(data, k.nama)
        };
        let l = k.label;
        let Some(v) = nilai else {
            if k.aturan.contains("wajib") || (k.aturan == "sandi" && id.is_none()) { e.push(format!("{l} wajib diisi.")); }
            continue;
        };
        for a in k.aturan.split('|') {
            let p: Vec<&str> = a.split(':').collect();
            match p[0] {
                "maks" => {
                    let m: usize = p[1].parse().unwrap();
                    if v.chars().count() > m { e.push(format!("{l} maksimal {m} karakter.")); }
                }
                "angka" => {
                    let (min, maks): (i64, i64) = (p[1].parse().unwrap(), p[2].parse().unwrap());
                    if !v.parse::<i64>().is_ok_and(|n| n >= min && n <= maks) {
                        e.push(format!("{l} harus berupa angka bulat {min} sampai {maks}."));
                    }
                }
                "alfa" if !v.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') => e.push(format!("{l} hanya boleh huruf, angka, strip, dan garis bawah.")),
                "email" if !v.split_once('@').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !v.contains(' ')) => e.push(format!("{l} harus berupa email yang valid.")),
                "role" if v != "admin" && v != "kasir" => e.push(format!("{l} tidak valid.")),
                "sandi" if v.chars().count() < 8 || v.len() > 72 => e.push(format!("{l} harus 8 sampai 72 karakter.")),
                "kategori" => {
                    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM product_categories WHERE id=?").bind(v).fetch_one(&st.db).await?;
                    if n == 0 { e.push(format!("{l} tidak ditemukan.")); }
                }
                "unik" => {
                    let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {tabel} WHERE {}=? AND id<>?", k.nama))
                        .bind(v).bind(id.unwrap_or(0)).fetch_one(&st.db).await?;
                    if n > 0 { e.push(format!("{l} sudah dipakai.")); }
                }
                _ => {}
            }
        }
    }
    // Satuan besar: nama, isi, dan harga harus diisi lengkap
    if tabel == "products" {
        let ada = |n| isi(data, n).is_some();
        if (ada("satuan_besar") || ada("isi_besar") || ada("harga_besar")) && !(ada("satuan_besar") && ada("isi_besar") && ada("harga_besar")) {
            e.push("Satuan besar, isi, dan harga satuan besar harus diisi semua.".into());
        }
    }
    Ok(e)
}

async fn simpan(st: AppState, sid: Sid, user: User, tipe: String, id: Option<i64>, data: Data) -> Result<Response, Galat> {
    let (tabel, kolom) = konfigurasi(&tipe)?;
    let daftar = format!("/master/{tipe}");
    let form = id.map(|i| format!("{daftar}?edit={i}")).unwrap_or_else(|| daftar.clone());
    let e = validasi(&st, tabel, &kolom, &data, id).await?;
    if !e.is_empty() {
        return Ok(gagal(&st, &sid, &form, e, &data));
    }
    let diri_sendiri = tipe == "user" && id == Some(user.id);
    if diri_sendiri && isi(&data, "role") != Some("admin") {
        return Ok(peringatan(&st, &sid, &form, "Anda tidak bisa menurunkan role sendiri."));
    }

    // Nama kolom berasal dari daftar tetap di atas, nilainya selalu di-bind
    let mut nama = vec![];
    let mut nilai: Vec<Option<String>> = vec![];
    let mut hash_baru = None;
    for k in &kolom {
        if k.nama == "password" {
            let Some((_, p)) = data.iter().find(|(n, p)| n == "password" && !p.is_empty()) else { continue };
            let h = bcrypt::hash(p, 12)?;
            hash_baru = Some(h.clone());
            nilai.push(Some(h));
        } else {
            nilai.push(isi(&data, k.nama).map(String::from));
        }
        nama.push(k.nama);
    }

    let mut tx = st.db.begin().await?;
    let mut lama = 0i64;
    if let Some(i) = id {
        let kol = if tipe == "produk" { "CAST(stok_gudang AS SIGNED)" } else { "CAST(0 AS SIGNED)" };
        lama = sqlx::query_scalar(&format!("SELECT {kol} FROM {tabel} WHERE id=? FOR UPDATE"))
            .bind(i).fetch_optional(&mut *tx).await?.ok_or_else(Galat::tidak_ada)?;
        if tipe == "produk" && isi(&data, "stok_lama").and_then(|v| v.parse::<i64>().ok()) != Some(lama) {
            return Ok(gagal(&st, &sid, &form, vec!["Stok sudah berubah sejak form dibuka. Muat ulang halaman.".into()], &data));
        }
    }
    let sql = match id {
        Some(_) => format!("UPDATE {tabel} SET {}=?, updated_at=NOW() WHERE id=?", nama.join("=?, ")),
        None => format!("INSERT INTO {tabel} ({}, created_at, updated_at) VALUES ({}, NOW(), NOW())", nama.join(", "), vec!["?"; nama.len()].join(", ")),
    };
    let mut q = sqlx::query(&sql);
    for v in nilai { q = q.bind(v); }
    if let Some(i) = id { q = q.bind(i); }
    let hasil = q.execute(&mut *tx).await?;
    if tipe == "produk" {
        let baru: i64 = isi(&data, "stok_gudang").and_then(|v| v.parse().ok()).unwrap_or(0);
        if baru != lama {
            sqlx::query("INSERT INTO stock_movements (product_id,jumlah,stok_akhir,keterangan,user_id,created_at,updated_at) VALUES (?,?,?,?,?,NOW(),NOW())")
                .bind(id.unwrap_or(hasil.last_insert_id() as i64)).bind(baru - lama).bind(baru)
                .bind(if id.is_some() { "Koreksi stok" } else { "Stok awal" }).bind(user.id)
                .execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    // Agar admin yang mengganti password sendiri tidak ikut ter-logout
    if let (true, Some(h)) = (diri_sendiri, hash_baru) {
        st.perbarui_hash(&sid, h);
    }
    Ok(sukses(&st, &sid, &daftar, "Data tersimpan."))
}

pub async fn tambah(State(st): State<AppState>, Extension(sid): Extension<Sid>, Admin(user): Admin, Path(tipe): Path<String>, Form(data): Form<Data>) -> Result<Response, Galat> {
    simpan(st, sid, user, tipe, None, data).await
}

pub async fn ubah(State(st): State<AppState>, Extension(sid): Extension<Sid>, Admin(user): Admin, Path((tipe, id)): Path<(String, i64)>, Form(data): Form<Data>) -> Result<Response, Galat> {
    simpan(st, sid, user, tipe, Some(id), data).await
}

pub async fn hapus(State(st): State<AppState>, Extension(sid): Extension<Sid>, Admin(user): Admin, Path((tipe, id)): Path<(String, i64)>) -> Result<Response, Galat> {
    let (tabel, _) = konfigurasi(&tipe)?;
    let daftar = format!("/master/{tipe}");
    if tipe == "user" && id == user.id {
        return Ok(peringatan(&st, &sid, &daftar, "Tidak bisa menghapus akun sendiri."));
    }
    match sqlx::query(&format!("DELETE FROM {tabel} WHERE id=?")).bind(id).execute(&st.db).await {
        Ok(r) if r.rows_affected() == 0 => Err(Galat::tidak_ada()),
        Ok(_) => Ok(sukses(&st, &sid, &daftar, "Data dihapus.")),
        Err(sqlx::Error::Database(_)) => Ok(peringatan(&st, &sid, &daftar, "Data sudah dipakai, tidak bisa dihapus.")),
        Err(e) => Err(e.into()),
    }
}
