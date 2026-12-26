mod auth;
mod dates;
mod error;
mod geocoding;
mod gedcom;
mod kinship;
mod media;
mod persons;
mod transfer;
mod trees;

use axum::{
    extract::{DefaultBodyLimit, Request},
    http::{header, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Router,
};
use sqlx::mysql::MySqlPoolOptions;
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}, time::Instant};

#[derive(Clone)]
pub struct AppState {
    pub db: sqlx::MySqlPool,
    pub geocoder: geocoding::Geocoder,
    pub upload_dir: PathBuf,
    pub secure_cookie: bool,
    /// Intentos fallidos de acceso por correo, para frenar la fuerza bruta.
    pub failures: Arc<Mutex<HashMap<String, (u32, Instant)>>>,
}

/// Exige una cabecera propia en las peticiones que modifican datos: un
/// formulario de otro sitio no puede enviarla (defensa CSRF).
async fn guard(req: Request, next: Next) -> Response {
    let safe = matches!(*req.method(), Method::GET | Method::HEAD);
    if !safe && !req.headers().contains_key("x-arbol") {
        return (StatusCode::FORBIDDEN, "Falta la cabecera X-Arbol").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, "nosniff".parse().unwrap());
    h.insert(header::X_FRAME_OPTIONS, "SAMEORIGIN".parse().unwrap());
    h.insert(header::REFERRER_POLICY, "same-origin".parse().unwrap());
    res
}

fn asset(mime: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, mime)], body)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    dotenvy::dotenv().ok();
    let url = std::env::var("DATABASE_URL").map_err(|_| "Falta DATABASE_URL (ver .env.example)")?;
    let db = MySqlPoolOptions::new().max_connections(10).connect(&url).await?;
    sqlx::migrate!().run(&db).await?;
    let geocoder = geocoding::Geocoder::new(
        std::env::var("GEOCODER_URL").unwrap_or_else(|_| "https://nominatim.openstreetmap.org/search".into()),
    )?;

    let upload_dir = PathBuf::from(std::env::var("UPLOAD_DIR").unwrap_or_else(|_| "data/uploads".into()));
    tokio::fs::create_dir_all(&upload_dir).await?;
    let state = AppState {
        db,
        geocoder,
        upload_dir,
        secure_cookie: std::env::var("SECURE_COOKIE").is_ok_and(|v| v == "true"),
        failures: Default::default(),
    };

    let api = Router::new()
        .route("/register", post(auth::register))
        .route("/login", post(auth::login))
        .route("/logout", post(auth::logout))
        .route("/me", get(auth::me))
        .route("/geocode", get(geocoding::lookup))
        .route("/trees", get(trees::list).post(trees::create))
        .route("/trees/{tree}", get(trees::show).put(trees::rename).delete(trees::remove))
        .route("/trees/{tree}/persons", post(persons::create_person))
        .route("/trees/{tree}/persons/{id}", put(persons::update_person).delete(persons::delete_person))
        .route("/trees/{tree}/unions", post(persons::create_union))
        .route("/trees/{tree}/unions/{id}", put(persons::update_union).delete(persons::delete_union))
        .route("/trees/{tree}/media", post(media::upload).layer(DefaultBodyLimit::max(media::MAX_FILE + 64 * 1024)))
        .route("/trees/{tree}/media/{id}", delete(media::remove))
        .route("/media/{id}", get(media::download))
        .route("/import", post(transfer::import).layer(DefaultBodyLimit::max(transfer::MAX_IMPORT)))
        .route("/trees/{tree}/export", get(transfer::export));

    let app = Router::new()
        .route("/", get(|| async { asset("text/html; charset=utf-8", include_str!("../static/index.html")) }))
        .route("/app.js", get(|| async { asset("text/javascript; charset=utf-8", include_str!("../static/app.js")) }))
        .route("/style.css", get(|| async { asset("text/css; charset=utf-8", include_str!("../static/style.css")) }))
        .nest("/api", api)
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn(guard))
        .with_state(state);

    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    println!("Árbol genealógico en http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async { let _ = tokio::signal::ctrl_c().await; })
        .await?;
    Ok(())
}
