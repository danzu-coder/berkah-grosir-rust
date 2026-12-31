//! Sesi, login, CSRF, header keamanan, dan rendering (pengganti bagian bawaan Laravel)
use axum::{
    body::{to_bytes, Body},
    extract::{ConnectInfo, Form, FromRequestParts, Request, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{Html, IntoResponse, Redirect, Response},
    Extension,
};
use minijinja::{context, Environment, Value};
use serde::Serialize;
use sqlx::MySqlPool;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const UMUR_SESI: Duration = Duration::from_secs(120 * 60);

pub type Data = Vec<(String, String)>;

#[derive(Default, Clone)]
pub struct Flash {
    pub ok: Option<String>,
    pub warn: Option<String>,
    pub errors: Vec<String>,
    pub old: HashMap<String, String>,
}

pub struct Sesi {
    user: Option<(i64, String)>, // id + hash password saat login
    csrf: String,
    flash: Flash,
    tujuan: Option<String>,
    dipakai: Instant,
}

impl Sesi {
    fn baru() -> Self {
        Sesi { user: None, csrf: acak(), flash: Flash::default(), tujuan: None, dipakai: Instant::now() }
    }
}

#[derive(Clone)]
pub struct AppState {
    pub db: MySqlPool,
    pub tpl: Arc<Environment<'static>>,
    pub diskon_maks: i64,
    // Menggunakan RwLock agar pembacaan lebih cepat dan tidak memblokir secara agresif seperti Mutex
    sesi: Arc<RwLock<HashMap<String, Sesi>>>,
    percobaan: Arc<RwLock<HashMap<String, Vec<Instant>>>>,
    pub token_faktur: Arc<RwLock<HashMap<String, Instant>>>,
}

#[derive(Clone)]
pub struct Sid(pub String);

fn acak() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

pub fn ribuan(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// "2026-12-31" menjadi "31/12/2026"
pub fn tgl(s: Option<String>) -> String {
    s.and_then(|s| chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
        .map(|d| d.format("%d/%m/%Y").to_string())
        .unwrap_or_else(|| "-".into())
}

impl AppState {
    pub fn new(db: MySqlPool) -> Self {
        let mut env = Environment::new();
        macro_rules! t {
            ($($n:literal),*) => { $( env.add_template($n, include_str!(concat!("../templates/", $n))).expect($n); )* };
        }
        t!("layout.html", "login.html", "dashboard.html", "stok.html", "laporan.html", "master.html",
           "faktur_index.html", "faktur_create.html", "faktur_show.html", "faktur_table.html",
           "partials/styles.html", "partials/responsive.html");
        env.add_filter("rp", |v: Value| ribuan(v.as_i64().unwrap_or(0)));
        env.add_filter("tgl", |v: Value| tgl(v.as_str().map(String::from)));
        AppState {
            db,
            tpl: Arc::new(env),
            diskon_maks: std::env::var("DISKON_MAKS_KASIR").ok().and_then(|v| v.parse().ok()).unwrap_or(5),
            sesi: Default::default(),
            percobaan: Default::default(),
            token_faktur: Default::default(),
        }
    }

    pub fn ubah_sesi<T>(&self, sid: &Sid, f: impl FnOnce(&mut Sesi) -> T) -> T {
        let mut m = self.sesi.write().expect("Gagal mendapatkan lock sesi");
        f(m.entry(sid.0.clone()).or_insert_with(Sesi::baru))
    }

    pub fn flash(&self, sid: &Sid, f: Flash) {
        self.ubah_sesi(sid, |s| s.flash = f);
    }

    pub fn perbarui_hash(&self, sid: &Sid, hash: String) {
        self.ubah_sesi(sid, |s| if let Some(u) = &mut s.user { u.1 = hash });
    }

    pub fn render<T: Serialize>(&self, sid: &Sid, user: Option<&User>, path: &str, nama: &str, data: T) -> Result<Response, Galat> {
        let (flash, csrf) = self.ubah_sesi(sid, |s| (std::mem::take(&mut s.flash), s.csrf.clone()));
        let html = self.tpl.get_template(nama)?.render(context! {
            user => user, path => path, csrf => csrf, ok => flash.ok, warn => flash.warn,
            errors => flash.errors, old => flash.old, ..Value::from_serialize(&data)
        })?;
        Ok(Html(html).into_response())
    }
}

pub fn kembali(st: &AppState, sid: &Sid, ke: &str, flash: Flash) -> Response {
    st.flash(sid, flash);
    Redirect::to(ke).into_response()
}

pub fn sukses(st: &AppState, sid: &Sid, ke: &str, pesan: impl Into<String>) -> Response {
    kembali(st, sid, ke, Flash { ok: Some(pesan.into()), ..Default::default() })
}

pub fn peringatan(st: &AppState, sid: &Sid, ke: &str, pesan: impl Into<String>) -> Response {
    kembali(st, sid, ke, Flash { warn: Some(pesan.into()), ..Default::default() })
}

pub fn gagal(st: &AppState, sid: &Sid, ke: &str, errors: Vec<String>, data: &Data) -> Response {
    let old = data.iter().filter(|(k, _)| k != "password" && k != "_token").cloned().collect();
    kembali(st, sid, ke, Flash { errors, old, ..Default::default() })
}

pub fn isi<'a>(data: &'a Data, key: &str) -> Option<&'a str> {
    data.iter().find(|(k, _)| k == key).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
}

pub struct Galat(StatusCode, String);

impl Galat {
    pub fn tidak_ada() -> Self {
        Galat(StatusCode::NOT_FOUND, "Halaman tidak ditemukan.".into())
    }
}

impl<E: std::error::Error> From<E> for Galat {
    fn from(e: E) -> Self {
        eprintln!("GALAT: {e}");
        Galat(StatusCode::INTERNAL_SERVER_ERROR, "Terjadi kesalahan di server. Lihat terminal.".into())
    }
}

impl IntoResponse for Galat {
    fn into_response(self) -> Response {
        (self.0, self.1).into_response()
    }
}

#[derive(Serialize, Clone, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub role: String,
}

impl User {
    pub fn admin(&self) -> bool {
        self.role == "admin"
    }
}

pub struct Masuk(pub User);
pub struct Admin(pub User);

impl FromRequestParts<AppState> for Masuk {
    type Rejection = Response;

    async fn from_request_parts(p: &mut Parts, st: &AppState) -> Result<Self, Response> {
        let sid = p.extensions.get::<Sid>().cloned().expect("middleware sesi");
        if let Some((id, hash)) = st.ubah_sesi(&sid, |s| s.user.clone()) {
            let u = sqlx::query_as::<_, User>("SELECT CAST(id AS SIGNED) id, name, role FROM users WHERE id=? AND password=?")
                .bind(id).bind(&hash).fetch_optional(&st.db).await
                .map_err(|e| Galat::from(e).into_response())?;
            if let Some(u) = u {
                return Ok(Masuk(u));
            }
            st.ubah_sesi(&sid, |s| s.user = None);
        }
        if p.method == Method::GET {
            let tujuan = p.uri.to_string();
            st.ubah_sesi(&sid, |s| s.tujuan = Some(tujuan));
        }
        Err(Redirect::to("/login").into_response())
    }
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = Response;

    async fn from_request_parts(p: &mut Parts, st: &AppState) -> Result<Self, Response> {
        let Masuk(u) = Masuk::from_request_parts(p, st).await?;
        if u.admin() { Ok(Admin(u)) } else { Err((StatusCode::FORBIDDEN, "Khusus administrator.").into_response()) }
    }
}

fn cookie_sid(h: &HeaderMap) -> Option<String> {
    h.get(header::COOKIE)?.to_str().ok()?.split(';').find_map(|c| c.trim().strip_prefix("grosir_sesi=").map(String::from))
}

pub async fn sesi(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let sid = {
        let mut m = st.sesi.write().expect("Gagal mendapatkan lock sesi");
        m.retain(|_, s| s.dipakai.elapsed() < UMUR_SESI);
        let id = cookie_sid(req.headers()).filter(|id| m.contains_key(id)).unwrap_or_else(acak);
        m.entry(id.clone()).or_insert_with(Sesi::baru).dipakai = Instant::now();
        Sid(id)
    };

    if req.method() == Method::POST {
        let (parts, body) = req.into_parts();
        let Ok(bytes) = to_bytes(body, 256 * 1024).await else {
            return StatusCode::PAYLOAD_TOO_LARGE.into_response();
        };
        let token = st.ubah_sesi(&sid, |s| s.csrf.clone());
        if !form_urlencoded::parse(&bytes).any(|(k, v)| k == "_token" && v == token) {
            return (StatusCode::from_u16(419).unwrap(), "Halaman kedaluwarsa. Muat ulang lalu coba lagi.").into_response();
        }
        req = Request::from_parts(parts, Body::from(bytes));
    }

    req.extensions_mut().insert(sid.clone());
    let mut res = next.run(req).await;
    if !res.headers().contains_key(header::SET_COOKIE) {
        pasang_cookie(&mut res, &sid);
    }
    let h = res.headers_mut();
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    res
}

fn pasang_cookie(res: &mut Response, sid: &Sid) {
    let is_prod = std::env::var("APP_ENV").map(|v| v == "production").unwrap_or(false);
    let secure_flag = if is_prod { "; Secure" } else { "" };
    let c = format!("grosir_sesi={}; Path=/; HttpOnly; SameSite=Lax{}", sid.0, secure_flag);
    res.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&c).unwrap());
}

fn putar_sesi(st: &AppState, lama: &Sid, user: Option<(i64, String)>) -> (Sid, Option<String>) {
    let mut m = st.sesi.write().expect("Gagal mendapatkan lock sesi");
    let tujuan = m.remove(&lama.0).and_then(|s| s.tujuan);
    let sid = Sid(acak());
    let mut s = Sesi::baru();
    s.user = user;
    m.insert(sid.0.clone(), s);
    (sid, tujuan)
}

pub async fn form_login(State(st): State<AppState>, Extension(sid): Extension<Sid>) -> Result<Response, Galat> {
    if st.ubah_sesi(&sid, |s| s.user.is_some()) {
        return Ok(Redirect::to("/dashboard").into_response());
    }
    st.render(&sid, None, "login", "login.html", context! {})
}

pub async fn login(
    State(st): State<AppState>,
    Extension(sid): Extension<Sid>,
    ConnectInfo(ip): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Form(data): Form<Data>,
) -> Result<Response, Galat> {
    // Ambil IP asli dari X-Forwarded-For (jika di belakang proxy seperti Nginx), fallback ke IP langsung
    let client_ip = headers.get("x-forwarded-for")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| ip.ip().to_string());

    {
        let mut m = st.percobaan.write().expect("Gagal mendapatkan lock percobaan");
        let v = m.entry(client_ip).or_default();
        v.retain(|t| t.elapsed() < Duration::from_secs(60));
        if v.len() >= 5 {
            return Ok((StatusCode::TOO_MANY_REQUESTS, Html("<h2>Terlalu banyak percobaan</h2><p>Tunggu sekitar satu menit.</p><a href=\"/login\">Kembali</a>")).into_response());
        }
        v.push(Instant::now());
    }

    let username = isi(&data, "username").unwrap_or("");
    let password = data.iter().find(|(k, _)| k == "password").map(|(_, v)| v.as_str()).unwrap_or("");
    
    let baris: Option<(i64, String)> = sqlx::query_as("SELECT CAST(id AS SIGNED), password FROM users WHERE username=?")
        .bind(username).fetch_optional(&st.db).await?;

    match baris {
        Some((id, hash)) => {
            // PENTING: Jalankan bcrypt di thread terpisah agar tidak memblokir async runtime (Mencegah DoS)
            let hash_clone = hash.clone();
            let password_clone = password.to_string();
            let is_valid = tokio::task::spawn_blocking(move || {
                bcrypt::verify(&password_clone, &hash_clone).unwrap_or(false)
            }).await.unwrap_or(false);

            if is_valid {
                let (baru, tujuan) = putar_sesi(&st, &sid, Some((id, hash)));
                let mut res = Redirect::to(tujuan.as_deref().unwrap_or("/dashboard")).into_response();
                pasang_cookie(&mut res, &baru);
                Ok(res)
            } else {
                Ok(gagal(&st, &sid, "/login", vec!["Username atau password salah.".into()], &data))
            }
        }
        None => Ok(gagal(&st, &sid, "/login", vec!["Username atau password salah.".into()], &data)),
    }
}

pub async fn logout(State(st): State<AppState>, Extension(sid): Extension<Sid>) -> Response {
    let (baru, _) = putar_sesi(&st, &sid, None);
    let mut res = Redirect::to("/login").into_response();
    pasang_cookie(&mut res, &baru);
    res
}

impl Sesi {
    pub fn flash_old(&self) -> Data {
        self.flash.old.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }
}