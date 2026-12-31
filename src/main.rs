mod db;
mod faktur;
mod laporan;
mod master;
mod web;

use axum::{middleware, response::Redirect, routing::{get, post}, Router};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL belum ada. Salin .env.example menjadi .env")?;
    let pool = db::siapkan(&url).await?;
    if std::env::args().any(|a| a == "seed") {
        db::seed(&pool).await?;
        println!("Data contoh selesai dibuat.");
        return Ok(());
    }
    let state = web::AppState::new(pool);

    // Pengganti routes/web.php
    let app = Router::new()
        .route("/", get(|| async { Redirect::to("/dashboard") }))
        .route("/login", get(web::form_login).post(web::login))
        .route("/logout", post(web::logout))
        .route("/dashboard", get(laporan::dashboard))
        .route("/laporan", get(laporan::laporan))
        .route("/stok", get(laporan::stok))
        .route("/faktur", get(faktur::index).post(faktur::store))
        .route("/faktur/baru", get(faktur::create))
        .route("/faktur/{id}", get(faktur::show))
        .route("/faktur/{id}/bayar", post(faktur::bayar))
        .route("/master/{tipe}", get(master::index).post(master::tambah))
        .route("/master/{tipe}/{id}", post(master::ubah))
        .route("/master/{tipe}/{id}/hapus", post(master::hapus))
        .layer(middleware::from_fn_with_state(state.clone(), web::sesi))
        .with_state(state);

    let addr = std::env::var("APP_ADDR").unwrap_or_else(|_| "127.0.0.1:8000".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("Berkah Grosir berjalan di http://{addr}  (Ctrl+C untuk berhenti)");
    axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await?;
    Ok(())
}
