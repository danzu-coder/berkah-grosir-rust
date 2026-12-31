//! Pengganti InvoiceController.php
use crate::db::hari_ini;
use crate::web::*;
use axum::{extract::{Form, Path, Query, State}, response::{IntoResponse, Redirect, Response}, Extension};
use chrono::{Days, NaiveDate};
use minijinja::context;
use serde::Serialize;
use sqlx::{MySql, MySqlPool, Transaction};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct Faktur {
    pub id: i64,
    pub no_faktur: String,
    pub customer_id: Option<i64>,
    pub jenis_transaksi: String,
    pub tanggal_faktur: String,
    pub tanggal_jatuh_tempo: Option<String>,
    pub total_subtotal: i64,
    pub diskon: i64,
    pub grand_total: i64,
    pub dibayar: i64,
    pub sisa_piutang: i64,
    pub status_bayar: String,
    pub nama_toko: Option<String>,
    pub alamat: Option<String>,
    pub petugas: String,
}

pub const SQL_FAKTUR: &str = "SELECT CAST(i.id AS SIGNED) id, i.no_faktur, CAST(i.customer_id AS SIGNED) customer_id, i.jenis_transaksi, \
DATE_FORMAT(i.tanggal_faktur,'%Y-%m-%d') tanggal_faktur, DATE_FORMAT(i.tanggal_jatuh_tempo,'%Y-%m-%d') tanggal_jatuh_tempo, \
CAST(i.total_subtotal AS SIGNED) total_subtotal, CAST(i.diskon AS SIGNED) diskon, CAST(i.grand_total AS SIGNED) grand_total, \
CAST(i.dibayar AS SIGNED) dibayar, CAST(i.sisa_piutang AS SIGNED) sisa_piutang, i.status_bayar, c.nama_toko, c.alamat, u.name petugas \
FROM sales_invoices i LEFT JOIN customers c ON c.id=i.customer_id JOIN users u ON u.id=i.user_id";

#[derive(Serialize, sqlx::FromRow, Clone)]
struct Produk {
    id: i64,
    nama_produk: String,
    satuan: String,
    satuan_besar: Option<String>,
    isi_besar: Option<i64>,
    harga_grosir: i64,
    harga_besar: Option<i64>,
    harga_pokok: i64,
    stok_gudang: i64,
}

const SQL_PRODUK: &str = "SELECT CAST(id AS SIGNED) id, nama_produk, satuan, satuan_besar, CAST(isi_besar AS SIGNED) isi_besar, \
CAST(harga_grosir AS SIGNED) harga_grosir, CAST(harga_besar AS SIGNED) harga_besar, CAST(harga_pokok AS SIGNED) harga_pokok, \
CAST(stok_gudang AS SIGNED) stok_gudang FROM products";

pub async fn index(
    State(st): State<AppState>,
    Extension(sid): Extension<Sid>,
    Masuk(user): Masuk,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Galat> {
    let hal: i64 = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1).clamp(1, 1_000_000);
    let mut rows: Vec<Faktur> = sqlx::query_as(&format!("{SQL_FAKTUR} ORDER BY i.id DESC LIMIT 21 OFFSET ?"))
        .bind((hal - 1) * 20).fetch_all(&st.db).await?;
    let lanjut = rows.len() > 20;
    rows.truncate(20);
    st.render(&sid, Some(&user), "faktur", "faktur_index.html", context! { rows => rows, hal => hal, lanjut => lanjut })
}

pub async fn create(State(st): State<AppState>, Extension(sid): Extension<Sid>, Masuk(user): Masuk) -> Result<Response, Galat> {
    let customers: Vec<(i64, String)> = sqlx::query_as("SELECT CAST(id AS SIGNED), nama_toko FROM customers ORDER BY nama_toko").fetch_all(&st.db).await?;
    let produk: Vec<Produk> = sqlx::query_as(&format!("{SQL_PRODUK} ORDER BY nama_produk")).fetch_all(&st.db).await?;
    // harga_pokok tidak dikirim ke browser
    let produk: BTreeMap<String, serde_json::Value> = produk.into_iter().map(|p| {
        let id = p.id.to_string();
        let mut v = serde_json::to_value(p).unwrap();
        v.as_object_mut().unwrap().remove("harga_pokok");
        (id, v)
    }).collect();
    // Baris barang yang sudah diisi dikembalikan bila validasi gagal
    let old = st.ubah_sesi(&sid, |s| baris_form(&s.flash_old()));
    let lama: Vec<_> = old.iter().map(|b| serde_json::json!({"product_id": b.0, "unit": b.1, "qty": b.2})).collect();
    st.render(&sid, Some(&user), "faktur/baru", "faktur_create.html", context! {
        customers => customers, produk => produk, lama => lama,
        token => uuid::Uuid::new_v4().to_string(),
        tempo_bawaan => hari_ini().checked_add_days(Days::new(14)).unwrap().to_string(),
    })
}

/// Membaca items[0][product_id], items[0][unit], items[0][qty]
fn baris_form(data: &Data) -> Vec<(String, String, String)> {
    let mut m: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
    for (k, v) in data {
        let Some(sisa) = k.strip_prefix("items[") else { continue };
        let Some((i, nama)) = sisa.trim_end_matches(']').split_once("][") else { continue };
        let Ok(i) = i.parse() else { continue };
        let b = m.entry(i).or_default();
        match nama {
            "product_id" => b.0 = v.clone(),
            "unit" => b.1 = v.clone(),
            "qty" => b.2 = v.clone(),
            _ => {}
        }
    }
    m.into_values().collect()
}

struct Masukan {
    customer: Option<i64>,
    jenis: String,
    jatuh_tempo: Option<NaiveDate>,
    metode: String,
    diskon: i64,
    dibayar: i64,
    items: Vec<(i64, bool, i64)>,
}

fn validasi(data: &Data) -> Result<Masukan, Vec<String>> {
    let mut e = vec![];
    let jenis = isi(data, "jenis_transaksi").unwrap_or("").to_string();
    let metode = isi(data, "metode").unwrap_or("").to_string();
    if !["tunai", "tempo"].contains(&jenis.as_str()) { e.push("Jenis transaksi tidak valid.".into()); }
    if !["tunai", "transfer"].contains(&metode.as_str()) { e.push("Metode tidak valid.".into()); }
    let customer = isi(data, "customer_id").and_then(|v| v.parse().ok());
    if jenis == "tempo" && customer.is_none() { e.push("Pelanggan wajib diisi.".into()); }
    let jatuh_tempo = isi(data, "tanggal_jatuh_tempo").and_then(|v| NaiveDate::parse_from_str(v, "%Y-%m-%d").ok());
    if jenis == "tempo" {
        match jatuh_tempo {
            None => e.push("Jatuh tempo wajib diisi.".into()),
            Some(t) if t < hari_ini() => e.push("Jatuh tempo tidak boleh sebelum hari ini.".into()),
            _ => {}
        }
    }
    let mut uang = |key: &str, label: &str| match isi(data, key).map(|v| v.parse::<i64>()) {
        None => 0,
        Some(Ok(n)) if (0..=1_000_000_000_000).contains(&n) => n,
        _ => { e.push(format!("{label} harus berupa angka bulat 0 sampai 1.000.000.000.000.")); 0 }
    };
    let diskon = uang("diskon", "Diskon");
    let dibayar = uang("dibayar", "Dibayar");
    let mut items = vec![];
    for (pid, unit, qty) in baris_form(data) {
        match (pid.parse::<i64>(), unit.as_str(), qty.trim().parse::<i64>()) {
            (Ok(p), "dasar" | "besar", Ok(q)) if (1..=100_000).contains(&q) => items.push((p, unit == "besar", q)),
            _ => e.push("Barang, satuan, atau qty tidak valid (qty 1 sampai 100000).".into()),
        }
    }
    if items.is_empty() && e.is_empty() { e.push("Items wajib diisi.".into()); }
    if e.is_empty() { Ok(Masukan { customer, jenis, jatuh_tempo, metode, diskon, dibayar, items }) } else { Err(e) }
}

enum Tolak {
    Aturan(String),
    Db(sqlx::Error),
}
impl From<sqlx::Error> for Tolak {
    fn from(e: sqlx::Error) -> Self { Tolak::Db(e) }
}
fn aturan<T>(s: impl Into<String>) -> Result<T, Tolak> {
    Err(Tolak::Aturan(s.into()))
}

/// Satu transaksi: kunci baris, cek stok, simpan faktur, kurangi stok
async fn simpan(db: &MySqlPool, m: &Masukan, user: &User, diskon_maks: i64) -> Result<(i64, String, Option<String>), Tolak> {
    let mut tx: Transaction<MySql> = db.begin().await?;
    let pelanggan: Option<(String, i64)> = match m.customer {
        Some(id) => match sqlx::query_as("SELECT nama_toko, CAST(plafon_kredit AS SIGNED) FROM customers WHERE id=? FOR UPDATE").bind(id).fetch_optional(&mut *tx).await? {
            Some(c) => Some(c),
            None => return aturan("Pelanggan tidak ditemukan."),
        },
        None => None,
    };
    // Kunci produk berurutan menurut id agar tidak saling mengunci
    let mut ids: Vec<i64> = m.items.iter().map(|i| i.0).collect();
    ids.sort();
    ids.dedup();
    let mut produk = BTreeMap::new();
    for id in ids {
        let p: Option<Produk> = sqlx::query_as(&format!("{SQL_PRODUK} WHERE id=? FOR UPDATE")).bind(id).fetch_optional(&mut *tx).await?;
        match p {
            Some(p) => { produk.insert(id, p); }
            None => return aturan("Komoditas tidak ditemukan."),
        }
    }

    let mut baris = vec![];
    let mut butuh: BTreeMap<i64, i64> = BTreeMap::new();
    let mut subtotal = 0i64;
    for &(pid, besar, qty) in &m.items {
        let p = &produk[&pid];
        let (satuan, isi_satuan, harga) = if besar {
            match (&p.satuan_besar, p.isi_besar, p.harga_besar) {
                (Some(s), Some(n), Some(h)) => (s.clone(), n, h),
                _ => return aturan(format!("{} tidak punya satuan besar.", p.nama_produk)),
            }
        } else {
            (p.satuan.clone(), 1, p.harga_grosir)
        };
        *butuh.entry(pid).or_default() += isi_satuan * qty;
        let jumlah = harga.checked_mul(qty).and_then(|j| subtotal.checked_add(j).map(|s| (j, s)));
        let Some((jumlah, baru)) = jumlah else { return aturan("Nilai faktur terlalu besar.") };
        subtotal = baru;
        baris.push((pid, satuan, isi_satuan, harga, p.harga_pokok * isi_satuan, qty, jumlah));
    }
    for (id, qty) in &butuh {
        let p = &produk[id];
        if *qty > p.stok_gudang {
            return aturan(format!("Stok {} kurang: tersedia {} {}, diminta {qty}.", p.nama_produk, p.stok_gudang, p.satuan));
        }
    }
    if m.diskon > subtotal { return aturan("Diskon melebihi subtotal."); }
    let maks = (subtotal as i128 * diskon_maks as i128 / 100) as i64;
    if !user.admin() && m.diskon > maks {
        return aturan(format!("Diskon kasir maksimal Rp {}.", ribuan(maks)));
    }
    let total = subtotal - m.diskon;
    let tempo = m.jenis == "tempo";
    let bayar = if tempo { m.dibayar } else { total };
    if bayar > total { return aturan("DP melebihi total faktur."); }
    let sisa = total - bayar;

    let mut warning = None;
    if let (true, Some((nama, plafon)), Some(cid)) = (sisa > 0, &pelanggan, m.customer) {
        let piutang: i64 = sqlx::query_scalar("SELECT CAST(COALESCE(SUM(sisa_piutang),0) AS SIGNED) FROM sales_invoices WHERE customer_id=?")
            .bind(cid).fetch_one(&mut *tx).await?;
        if piutang + sisa > *plafon {
            warning = Some(format!("Peringatan: piutang {nama} melampaui plafon kredit."));
        }
    }

    let today = hari_ini();
    sqlx::query("INSERT IGNORE INTO invoice_counters (tanggal,urut) VALUES (?,0)").bind(today).execute(&mut *tx).await?;
    let urut: i64 = sqlx::query_scalar("SELECT CAST(urut AS SIGNED) FROM invoice_counters WHERE tanggal=? FOR UPDATE").bind(today).fetch_one(&mut *tx).await?;
    let urut = urut + 1;
    sqlx::query("UPDATE invoice_counters SET urut=? WHERE tanggal=?").bind(urut).bind(today).execute(&mut *tx).await?;
    let no = format!("FAK-GRO-{}-{urut:04}", today.format("%Y%m%d"));
    let status = if sisa == 0 { "lunas" } else if bayar > 0 { "sebagian" } else { "tempo" };

    let id = sqlx::query("INSERT INTO sales_invoices (no_faktur,customer_id,jenis_transaksi,tanggal_faktur,tanggal_jatuh_tempo,total_subtotal,diskon,grand_total,dibayar,sisa_piutang,status_bayar,metode,user_id,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,NOW(),NOW())")
        .bind(&no).bind(m.customer).bind(&m.jenis).bind(today).bind(if tempo { m.jatuh_tempo } else { None })
        .bind(subtotal).bind(m.diskon).bind(total).bind(bayar).bind(sisa).bind(status).bind(&m.metode).bind(user.id)
        .execute(&mut *tx).await?.last_insert_id() as i64;
    for (pid, satuan, isi_satuan, harga, pokok, qty, jumlah) in baris {
        sqlx::query("INSERT INTO sales_invoice_details (invoice_id,product_id,satuan,isi,harga_satuan,harga_pokok,kuantiti,subtotal,created_at,updated_at) VALUES (?,?,?,?,?,?,?,?,NOW(),NOW())")
            .bind(id).bind(pid).bind(satuan).bind(isi_satuan).bind(harga).bind(pokok).bind(qty).bind(jumlah)
            .execute(&mut *tx).await?;
    }
    // Catat semua pembayaran awal, baik transaksi tunai maupun tempo/DP.
    // Sebelumnya pembayaran transaksi tunai tidak masuk tabel payments,
    // sehingga riwayat pembayaran pada detail faktur tampak kosong.
    if bayar > 0 {
        sqlx::query("INSERT INTO payments (invoice_id,jumlah,metode,user_id,created_at,updated_at) VALUES (?,?,?,?,NOW(),NOW())")
            .bind(id).bind(bayar).bind(&m.metode).bind(user.id).execute(&mut *tx).await?;
    }
    for (pid, qty) in butuh {
        sqlx::query("UPDATE products SET stok_gudang=stok_gudang-?, updated_at=NOW() WHERE id=?").bind(qty).bind(pid).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO stock_movements (product_id,jumlah,stok_akhir,keterangan,user_id,created_at,updated_at) VALUES (?,?,?,?,?,NOW(),NOW())")
            .bind(pid).bind(-qty).bind(produk[&pid].stok_gudang - qty).bind(&no).bind(user.id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok((id, no, warning))
}

pub async fn store(State(st): State<AppState>, Extension(sid): Extension<Sid>, Masuk(user): Masuk, Form(data): Form<Data>) -> Result<Response, Galat> {
    const FORM: &str = "/faktur/baru";
    let m = match validasi(&data) {
        Ok(m) => m,
        Err(e) => return Ok(gagal(&st, &sid, FORM, e, &data)),
    };
    let Some(token) = isi(&data, "form_token").and_then(|t| uuid::Uuid::parse_str(t).ok()).map(|u| u.to_string()) else {
        return Ok(gagal(&st, &sid, FORM, vec!["Form token tidak valid, muat ulang halaman.".into()], &data));
    };
    // Satu form hanya boleh menghasilkan satu faktur
    let baru = {
        let mut t = st.token_faktur.write().unwrap();
        t.retain(|_, w| w.elapsed() < Duration::from_secs(86_400));
        t.insert(token.clone(), Instant::now()).is_none()
    };
    if !baru {
        return Ok(peringatan(&st, &sid, "/faktur", "Form ini sudah dikirim. Cek daftar faktur."));
    }
    let mut ulang = 0;
    loop {
        match simpan(&st.db, &m, &user, st.diskon_maks).await {
            Ok((id, no, warn)) => {
                st.flash(&sid, Flash { ok: Some(format!("Faktur {no} tersimpan.")), warn, ..Default::default() });
                return Ok(Redirect::to(&format!("/faktur/{id}")).into_response());
            }
            // Ulangi bila terjadi deadlock (SQLSTATE 40001)
            Err(Tolak::Db(e)) if ulang < 2 && e.as_database_error().and_then(|d| d.code()).as_deref() == Some("40001") => ulang += 1,
            Err(e) => {
                st.token_faktur.write().unwrap().remove(&token);
                return match e {
                    Tolak::Aturan(p) => Ok(gagal(&st, &sid, FORM, vec![p], &data)),
                    Tolak::Db(e) => Err(e.into()),
                };
            }
        }
    }
}

#[derive(Serialize, sqlx::FromRow)]
struct Baris {
    nama_produk: String,
    kuantiti: i64,
    satuan: String,
    harga_satuan: i64,
    subtotal: i64,
}

pub async fn show(State(st): State<AppState>, Extension(sid): Extension<Sid>, Masuk(user): Masuk, Path(id): Path<i64>) -> Result<Response, Galat> {
    let inv: Faktur = sqlx::query_as(&format!("{SQL_FAKTUR} WHERE i.id=?")).bind(id).fetch_optional(&st.db).await?.ok_or_else(Galat::tidak_ada)?;
    let detail: Vec<Baris> = sqlx::query_as("SELECT p.nama_produk, CAST(d.kuantiti AS SIGNED) kuantiti, d.satuan, CAST(d.harga_satuan AS SIGNED) harga_satuan, CAST(d.subtotal AS SIGNED) subtotal FROM sales_invoice_details d JOIN products p ON p.id=d.product_id WHERE d.invoice_id=? ORDER BY d.id")
        .bind(id).fetch_all(&st.db).await?;
    let bayar: Vec<(String, i64, String)> = sqlx::query_as("SELECT COALESCE(DATE_FORMAT(created_at,'%Y-%m-%d %H:%i:%s'),''), CAST(jumlah AS SIGNED), metode FROM payments WHERE invoice_id=? ORDER BY id")
        .bind(id).fetch_all(&st.db).await?;
    st.render(&sid, Some(&user), "faktur/detail", "faktur_show.html", context! { inv => inv, detail => detail, bayar => bayar })
}

pub async fn bayar(State(st): State<AppState>, Extension(sid): Extension<Sid>, Masuk(user): Masuk, Path(id): Path<i64>, Form(data): Form<Data>) -> Result<Response, Galat> {
    let ke = format!("/faktur/{id}");
    let jumlah = isi(&data, "jumlah").and_then(|v| v.parse::<i64>().ok()).filter(|n| *n >= 1);
    let metode = isi(&data, "metode").filter(|m| ["tunai", "transfer"].contains(m));
    let (Some(jumlah), Some(metode)) = (jumlah, metode) else {
        return Ok(gagal(&st, &sid, &ke, vec!["Jumlah atau metode pembayaran tidak valid.".into()], &data));
    };
    let mut tx = st.db.begin().await?;
    let (dibayar, sisa): (i64, i64) = sqlx::query_as("SELECT CAST(dibayar AS SIGNED), CAST(sisa_piutang AS SIGNED) FROM sales_invoices WHERE id=? FOR UPDATE")
        .bind(id).fetch_optional(&mut *tx).await?.ok_or_else(Galat::tidak_ada)?;
    if jumlah > sisa {
        return Ok(gagal(&st, &sid, &ke, vec!["Pembayaran melebihi sisa piutang.".into()], &data));
    }
    let sisa = sisa - jumlah;
    sqlx::query("UPDATE sales_invoices SET dibayar=?, sisa_piutang=?, status_bayar=?, updated_at=NOW() WHERE id=?")
        .bind(dibayar + jumlah).bind(sisa).bind(if sisa > 0 { "sebagian" } else { "lunas" }).bind(id).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO payments (invoice_id,jumlah,metode,user_id,created_at,updated_at) VALUES (?,?,?,?,NOW(),NOW())")
        .bind(id).bind(jumlah).bind(metode).bind(user.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(sukses(&st, &sid, &ke, "Pembayaran dicatat."))
}
