use crate::{error::{AppError, Result}, AppState};
use argon2::{password_hash::{rand_core::OsRng, PasswordHash, SaltString}, Argon2, PasswordHasher, PasswordVerifier};
use axum::{extract::{FromRequestParts, State}, http::{request::Parts, StatusCode}, Json};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const COOKIE: &str = "sesion";

/// Usuario autenticado. Añadirlo como argumento de un handler lo protege.
pub struct User { pub id: i64, pub email: String }

fn digest(token: &str) -> String { hex::encode(Sha256::digest(token.as_bytes())) }

impl FromRequestParts<AppState> for User {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        let jar = CookieJar::from_headers(&parts.headers);
        let token = jar.get(COOKIE).ok_or_else(AppError::unauthorized)?.value().to_owned();
        let row: Option<(i64, String)> = sqlx::query_as(
            "SELECT u.id, u.email FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = ? AND s.expires_at > UTC_TIMESTAMP()")
            .bind(digest(&token)).fetch_optional(&state.db).await?;
        row.map(|(id, email)| User { id, email }).ok_or_else(AppError::unauthorized)
    }
}

#[derive(Deserialize)]
pub struct Credentials { email: String, password: String }

async fn open_session(state: &AppState, jar: CookieJar, user_id: i64) -> Result<CookieJar> {
    let mut raw = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    let token = hex::encode(raw);
    sqlx::query("DELETE FROM sessions WHERE expires_at <= UTC_TIMESTAMP()").execute(&state.db).await?;
    sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at)
                 VALUES (?, ?, UTC_TIMESTAMP() + INTERVAL 30 DAY)")
        .bind(digest(&token)).bind(user_id).execute(&state.db).await?;
    let cookie = Cookie::build((COOKIE, token))
        .path("/").http_only(true).same_site(SameSite::Strict).secure(state.secure_cookie).build();
    Ok(jar.add(cookie))
}

async fn hash_password(password: String) -> Result<String> {
    // Argon2 es costoso a propósito: fuera del hilo asíncrono.
    tokio::task::spawn_blocking(move || {
        Argon2::default().hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng)).map(|h| h.to_string())
    }).await.ok().and_then(|r| r.ok())
      .ok_or_else(|| AppError(StatusCode::INTERNAL_SERVER_ERROR, "No se pudo cifrar la contraseña".into()))
}

pub async fn register(State(state): State<AppState>, jar: CookieJar, Json(c): Json<Credentials>)
    -> Result<(CookieJar, Json<Value>)> {
    let email = c.email.trim().to_lowercase();
    if email.len() > 190 || !email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.')) {
        return Err(AppError::bad("Correo no válido"));
    }
    if !(8..=200).contains(&c.password.chars().count()) {
        return Err(AppError::bad("La contraseña debe tener entre 8 y 200 caracteres"));
    }
    let hash = hash_password(c.password).await?;
    let id = sqlx::query("INSERT INTO users (email, password_hash) VALUES (?, ?)")
        .bind(&email).bind(hash).execute(&state.db).await
        .map_err(|e| match e.as_database_error() {
            Some(d) if d.is_unique_violation() => AppError(StatusCode::CONFLICT, "Ese correo ya está registrado".into()),
            _ => e.into(),
        })?.last_insert_id() as i64;
    Ok((open_session(&state, jar, id).await?, Json(json!({ "email": email }))))
}

pub async fn login(State(state): State<AppState>, jar: CookieJar, Json(c): Json<Credentials>)
    -> Result<(CookieJar, Json<Value>)> {
    if c.email.len() > 190 || c.password.chars().count() > 200 {
        return Err(AppError(StatusCode::UNAUTHORIZED, "Correo o contraseña incorrectos".into()));
    }
    let email = c.email.trim().to_lowercase();
    const WINDOW: Duration = Duration::from_secs(15 * 60);
    {
        let mut f = state.failures.lock().unwrap();
        f.retain(|_, (_, since)| since.elapsed() < WINDOW);
        if f.get(&email).is_some_and(|(n, _)| *n >= 10) {
            return Err(AppError(StatusCode::TOO_MANY_REQUESTS, "Demasiados intentos; espera 15 minutos".into()));
        }
    }
    let row: Option<(i64, String)> = sqlx::query_as("SELECT id, password_hash FROM users WHERE email = ?")
        .bind(&email).fetch_optional(&state.db).await?;
    let found = match row {
        Some((id, hash)) => {
            let password = c.password;
            tokio::task::spawn_blocking(move || PasswordHash::new(&hash)
                .is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok()))
                .await.unwrap_or(false).then_some(id)
        }
        None => { hash_password(c.password).await?; None } // mismo tiempo de respuesta
    };
    let Some(id) = found else {
        state.failures.lock().unwrap().entry(email).or_insert((0, Instant::now())).0 += 1;
        return Err(AppError(StatusCode::UNAUTHORIZED, "Correo o contraseña incorrectos".into()));
    };
    state.failures.lock().unwrap().remove(&email);
    Ok((open_session(&state, jar, id).await?, Json(json!({ "email": email }))))
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Result<(CookieJar, Json<Value>)> {
    if let Some(c) = jar.get(COOKIE) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = ?").bind(digest(c.value())).execute(&state.db).await?;
    }
    Ok((jar.remove(Cookie::build(COOKIE).path("/")), Json(json!({}))))
}

pub async fn me(user: User) -> Json<Value> { Json(json!({ "email": user.email })) }
