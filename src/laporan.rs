//! Pengganti ReportController.php
use crate::db::hari_ini;
use crate::faktur::{Faktur, SQL_FAKTUR};
use crate::web::*;
use axum::{extract::{Query, State}, http::header, response::{IntoResponse, Response}, Extension};
use chrono::{Days, NaiveDate};
use minijinja::context;
use serde::Serialize;
use std::collections::HashMap;

pub async fn dashboard(State(st): State<AppState>, Extension(sid): Extension<Sid>, Masuk(user): Masuk) -> Result<Response, Galat> {
    let today = hari_ini();
    let mut tren = vec![];
    let (mut omset, mut jumlah) = (0, 0);
    for i in (0..7).rev() {
        let hari = today.checked_sub_days(Days::new(i)).unwrap();
        let (nilai, n): (i64, i64) = sqlx::query_as("SELECT CAST(COALESCE(SUM(grand_total),0) AS SIGNED), COUNT(*) FROM sales_invoices WHERE tanggal_faktur=?")
            .bind(hari).fetch_one(&st.db).await?;
        if i == 0 { (omset, jumlah) = (nilai, n); }
        tren.push((hari.format("%d/%m").to_string(), nilai));
    }
    let maks = tren.iter().map(|t| t.1).max().unwrap_or(0).max(1);
    let tren: Vec<_> = tren.into_iter().map(|(h, n)| (h, n, n as f64 / maks as f64 * 100.0)).collect();
    let piutang: i64 = sqlx::query_scalar("SELECT CAST(COALESCE(SUM(sisa_piutang),0) AS SIGNED) FROM sales_invoices").fetch_one(&st.db).await?;
    // stok_gudang <= stok_minimum * 1.2
    let kritis: Vec<(String, i64, String)> = sqlx::query_as("SELECT nama_produk, CAST(stok_gudang AS SIGNED), satuan FROM products WHERE stok_gudang*5 <= stok_minimum*6 ORDER BY id")
        .fetch_all(&st.db).await?;
    let rows: Vec<Faktur> = sqlx::query_as(&format!("{SQL_FAKTUR} ORDER BY i.id DESC LIMIT 8")).fetch_all(&st.db).await?;
    st.render(&sid, Some(&user), "dashboard", "dashboard.html", context! {
        omset => omset, jumlah => jumlah, piutang => piutang, kritis => kritis, tren => tren, rows => rows
    })
}

#[derive(sqlx::FromRow)]
struct Detail {
    invoice_id: i64,
    category_id: i64,
    subtotal: i64,
    harga_pokok: i64,
    kuantiti: i64,
}

#[derive(Serialize)]
struct BarisLaporan {
    #[serde(flatten)]
    f: Faktur,
    item: usize,
    nilai: i64,
    nilai_sisa: i64,
}

fn csv_sel(s: &str) -> String {
    if s.chars().any(|c| matches!(c, ',' | '"' | '\n' | '\r' | ' ')) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

pub async fn laporan(
    State(st): State<AppState>,
    Extension(sid): Extension<Sid>,
    Masuk(user): Masuk,
    Query(q): Query<HashMap<String, String>>,
) -> Result<Response, Galat> {
    let ambil = |k: &str| q.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
    let tanggal = |k: &str| ambil(k).and_then(|v| NaiveDate::parse_from_str(v, "%Y-%m-%d").ok());
    let angka = |k: &str| ambil(k).and_then(|v| v.parse::<i64>().ok());
    let (dari, sampai) = (tanggal("dari"), tanggal("sampai"));
    let (customer, cat) = (angka("customer_id"), angka("category_id"));
    let status = ambil("status").filter(|s| ["lunas", "tempo", "sebagian"].contains(s));

    let semua: Vec<Faktur> = sqlx::query_as(&format!("{SQL_FAKTUR} ORDER BY i.id")).fetch_all(&st.db).await?;
    let mut detail: HashMap<i64, Vec<Detail>> = HashMap::new();
    for d in sqlx::query_as::<_, Detail>("SELECT CAST(d.invoice_id AS SIGNED) invoice_id, CAST(p.category_id AS SIGNED) category_id, CAST(d.subtotal AS SIGNED) subtotal, CAST(d.harga_pokok AS SIGNED) harga_pokok, CAST(d.kuantiti AS SIGNED) kuantiti FROM sales_invoice_details d JOIN products p ON p.id=d.product_id")
        .fetch_all(&st.db).await? {
        detail.entry(d.invoice_id).or_default().push(d);
    }

    let hari = hari_ini().to_string();
    let (mut kotor, mut hpp, mut diskon, mut jatuh) = (0i64, 0i64, 0f64, 0i64);
    let mut rows = vec![];
    for f in semua {
        let tgl_f = NaiveDate::parse_from_str(&f.tanggal_faktur, "%Y-%m-%d").ok();
        if dari.is_some_and(|d| tgl_f < Some(d)) || sampai.is_some_and(|d| tgl_f > Some(d)) { continue; }
        if customer.is_some_and(|c| f.customer_id != Some(c)) { continue; }
        match status {
            Some("tempo") if f.sisa_piutang <= 0 => continue,
            Some(s) if s != "tempo" && f.status_bayar != s => continue,
            _ => {}
        }
        let baris: Vec<&Detail> = detail.get(&f.id).map(|v| v.iter().filter(|d| cat.is_none_or(|c| d.category_id == c)).collect()).unwrap_or_default();
        if cat.is_some() && baris.is_empty() { continue; }
        // Bila difilter kategori, diskon dan piutang dibagi proporsional
        let sub: i64 = baris.iter().map(|d| d.subtotal).sum();
        let porsi = if f.total_subtotal > 0 { sub as f64 / f.total_subtotal as f64 } else { 0.0 };
        let nilai = if cat.is_some() { (f.grand_total as f64 * porsi).round() as i64 } else { f.grand_total };
        let nilai_sisa = if cat.is_some() { (f.sisa_piutang as f64 * porsi).round() as i64 } else { f.sisa_piutang };
        kotor += sub;
        hpp += baris.iter().map(|d| d.harga_pokok * d.kuantiti).sum::<i64>();
        diskon += f.diskon as f64 * porsi;
        if f.sisa_piutang > 0 && f.tanggal_jatuh_tempo.as_ref().is_some_and(|t| *t <= hari) { jatuh += nilai_sisa; }
        rows.push(BarisLaporan { item: baris.len(), nilai, nilai_sisa, f });
    }

    if ambil("export") == Some("csv") {
        let mut out = String::from("\"No. Faktur\",Tanggal,Toko,\"Total Item\",\"Grand Total\",Pembayaran,\"Jatuh Tempo\",Status\n");
        for r in &rows {
            let mut nama = r.f.nama_toko.clone().unwrap_or_else(|| "Pembeli Umum".into());
            // Cegah formula berbahaya saat CSV dibuka di Excel
            if matches!(nama.chars().next(), Some('=' | '+' | '-' | '@')) { nama.insert(0, '\''); }
            let sel = [r.f.no_faktur.clone(), r.f.tanggal_faktur.clone(), nama, r.item.to_string(), r.nilai.to_string(),
                r.f.jenis_transaksi.clone(), r.f.tanggal_jatuh_tempo.clone().unwrap_or_default(), r.f.status_bayar.clone()];
            out.push_str(&sel.iter().map(|s| csv_sel(s)).collect::<Vec<_>>().join(","));
            out.push('\n');
        }
        return Ok(([(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"laporan-penjualan.csv\"")], out).into_response());
    }

    let customers: Vec<(i64, String)> = sqlx::query_as("SELECT CAST(id AS SIGNED), nama_toko FROM customers ORDER BY id").fetch_all(&st.db).await?;
    let categories: Vec<(i64, String)> = sqlx::query_as("SELECT CAST(id AS SIGNED), nama_kategori FROM product_categories ORDER BY id").fetch_all(&st.db).await?;
    let mut ringkasan = vec![("Penjualan kotor", kotor), ("Piutang jatuh tempo", jatuh)];
    // HPP dan laba hanya untuk admin
    if user.admin() {
        ringkasan.push(("Estimasi HPP", hpp));
        ringkasan.push(("Estimasi laba kotor", (kotor as f64 - diskon - hpp as f64).round() as i64));
    }
    st.render(&sid, Some(&user), "laporan", "laporan.html", context! {
        rows => rows, f => q, ringkasan => ringkasan, customers => customers, categories => categories
    })
}

pub async fn stok(State(st): State<AppState>, Extension(sid): Extension<Sid>, Admin(user): Admin, Query(q): Query<HashMap<String, String>>) -> Result<Response, Galat> {
    let hal: i64 = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1).clamp(1, 1_000_000);
    let mut rows: Vec<(String, String, i64, String, i64, String)> = sqlx::query_as("SELECT COALESCE(DATE_FORMAT(m.created_at,'%Y-%m-%d %H:%i:%s'),''), p.nama_produk, CAST(m.jumlah AS SIGNED), p.satuan, CAST(m.stok_akhir AS SIGNED), m.keterangan FROM stock_movements m JOIN products p ON p.id=m.product_id ORDER BY m.id DESC LIMIT 31 OFFSET ?")
        .bind((hal - 1) * 30).fetch_all(&st.db).await?;
    let lanjut = rows.len() > 30;
    rows.truncate(30);
    st.render(&sid, Some(&user), "stok", "stok.html", context! { rows => rows, hal => hal, lanjut => lanjut })
}
