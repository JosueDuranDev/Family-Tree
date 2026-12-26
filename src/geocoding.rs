use crate::{
    auth::User,
    error::{AppError, Result},
    AppState,
};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    Json,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sqlx::{MySqlConnection, MySqlPool};
use std::{sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct Geocoder {
    client: Client,
    endpoint: String,
    request_lock: Arc<Mutex<()>>,
}

impl Geocoder {
    pub fn new(endpoint: String) -> std::result::Result<Self, reqwest::Error> {
        Ok(Self {
            client: Client::builder()
                .user_agent("Family-Tree/0.1 (genealogy application; https://github.com/JosueDuranDev/Family-Tree)")
                .timeout(Duration::from_secs(15))
                .build()?,
            endpoint,
            request_lock: Arc::new(Mutex::new(())),
        })
    }
}

#[derive(Debug, Deserialize)]
pub struct PlaceQuery {
    place: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct GeocodeResult {
    found: bool,
    city: Option<String>,
    display_name: Option<String>,
    latitude: Option<f64>,
    longitude: Option<f64>,
}

#[derive(Deserialize)]
struct NominatimPlace {
    lat: String,
    lon: String,
    display_name: String,
    address: Option<NominatimAddress>,
}

#[derive(Deserialize)]
struct NominatimAddress {
    city: Option<String>,
    town: Option<String>,
    village: Option<String>,
    municipality: Option<String>,
    county: Option<String>,
    state: Option<String>,
    country: Option<String>,
}

fn place_key(place: &str) -> String {
    place
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn result_from_row(
    row: (
        bool,
        Option<String>,
        Option<String>,
        Option<f64>,
        Option<f64>,
    ),
) -> GeocodeResult {
    GeocodeResult {
        found: row.0,
        city: row.1,
        display_name: row.2,
        latitude: row.3,
        longitude: row.4,
    }
}

async fn cached(pool: &MySqlPool, key: &str) -> Result<Option<GeocodeResult>> {
    let row = sqlx::query_as::<_, (bool, Option<String>, Option<String>, Option<f64>, Option<f64>)>(
        "SELECT found, city, display_name, latitude, longitude FROM place_geocodes WHERE place_key = ?",
    )
    .bind(key)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(result_from_row))
}

async fn cached_connection(db: &mut MySqlConnection, key: &str) -> Result<Option<GeocodeResult>> {
    let row = sqlx::query_as::<_, (bool, Option<String>, Option<String>, Option<f64>, Option<f64>)>(
        "SELECT found, city, display_name, latitude, longitude FROM place_geocodes WHERE place_key = ?",
    )
    .bind(key)
    .fetch_optional(db)
    .await?;
    Ok(row.map(result_from_row))
}

async fn cache_result(db: &mut MySqlConnection, key: &str, result: &GeocodeResult) -> Result<()> {
    sqlx::query(
        "INSERT INTO place_geocodes (place_key, found, city, display_name, latitude, longitude)
         VALUES (?, ?, ?, ?, ?, ?)
         ON DUPLICATE KEY UPDATE found=VALUES(found), city=VALUES(city),
           display_name=VALUES(display_name), latitude=VALUES(latitude), longitude=VALUES(longitude)",
    )
    .bind(key)
    .bind(result.found)
    .bind(&result.city)
    .bind(&result.display_name)
    .bind(result.latitude)
    .bind(result.longitude)
    .execute(db)
    .await?;
    Ok(())
}

async fn geocode(s: &AppState, key: &str, place: &str) -> Result<GeocodeResult> {
    if let Some(result) = cached(&s.db, key).await? {
        return Ok(result);
    }

    let _request_guard = s.geocoder.request_lock.lock().await;
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT id FROM geocode_rate_limit WHERE id = 1 FOR UPDATE")
        .fetch_one(&mut *tx)
        .await?;
    if let Some(result) = cached_connection(&mut tx, key).await? {
        tx.commit().await?;
        return Ok(result);
    }
    let elapsed: i64 = sqlx::query_scalar(
        "SELECT TIMESTAMPDIFF(MICROSECOND, last_requested_at, CURRENT_TIMESTAMP(6))
         FROM geocode_rate_limit WHERE id = 1",
    )
    .fetch_one(&mut *tx)
    .await?;
    let wait_micros = 1_100_000_i64.saturating_sub(elapsed.max(0));
    if wait_micros > 0 {
        tokio::time::sleep(Duration::from_micros(wait_micros as u64)).await;
    }

    sqlx::query(
        "UPDATE geocode_rate_limit SET last_requested_at = CURRENT_TIMESTAMP(6) WHERE id = 1",
    )
    .execute(&mut *tx)
    .await?;

    let response = match s
        .geocoder
        .client
        .get(&s.geocoder.endpoint)
        .query(&[
            ("q", place),
            ("format", "jsonv2"),
            ("limit", "1"),
            ("addressdetails", "1"),
        ])
        .header("Accept-Language", "es")
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            tx.commit().await?;
            eprintln!(
                "geocoding provider request failed (timeout: {})",
                error.is_timeout()
            );
            return Err(AppError(
                StatusCode::BAD_GATEWAY,
                "No se pudo consultar el servicio de lugares".into(),
            ));
        }
    };
    if !response.status().is_success() {
        let status = response.status();
        tx.commit().await?;
        eprintln!("geocoding provider returned HTTP {status}");
        return Err(AppError(
            StatusCode::BAD_GATEWAY,
            format!("El servicio de lugares respondió con HTTP {status}"),
        ));
    }
    let places: Vec<NominatimPlace> = match response.json().await {
        Ok(places) => places,
        Err(_) => {
            tx.commit().await?;
            eprintln!("geocoding provider returned an invalid response");
            return Err(AppError(
                StatusCode::BAD_GATEWAY,
                "El servicio de lugares devolvió una respuesta no válida".into(),
            ));
        }
    };
    let result = match places.into_iter().next() {
        Some(place) => match parse_place(place) {
            Ok(result) => result,
            Err(error) => {
                tx.commit().await?;
                return Err(error);
            }
        },
        None => GeocodeResult {
            found: false,
            city: None,
            display_name: None,
            latitude: None,
            longitude: None,
        },
    };
    cache_result(&mut tx, key, &result).await?;
    tx.commit().await?;
    Ok(result)
}

fn parse_place(place: NominatimPlace) -> Result<GeocodeResult> {
    let latitude = place.lat.parse::<f64>().map_err(|_| {
        AppError(
            StatusCode::BAD_GATEWAY,
            "El servicio de lugares devolvió coordenadas no válidas".into(),
        )
    })?;
    let longitude = place.lon.parse::<f64>().map_err(|_| {
        AppError(
            StatusCode::BAD_GATEWAY,
            "El servicio de lugares devolvió coordenadas no válidas".into(),
        )
    })?;
    if !latitude.is_finite()
        || !(-90.0..=90.0).contains(&latitude)
        || !longitude.is_finite()
        || !(-180.0..=180.0).contains(&longitude)
    {
        return Err(AppError(
            StatusCode::BAD_GATEWAY,
            "El servicio de lugares devolvió coordenadas no válidas".into(),
        ));
    }
    let city = place.address.and_then(|a| {
        a.city
            .or(a.town)
            .or(a.village)
            .or(a.municipality)
            .or(a.county)
            .or(a.state)
            .or(a.country)
    });
    Ok(GeocodeResult {
        found: true,
        city,
        display_name: Some(place.display_name),
        latitude: Some(latitude),
        longitude: Some(longitude),
    })
}

pub async fn lookup(
    _user: User,
    State(s): State<AppState>,
    Query(query): Query<PlaceQuery>,
) -> Result<Json<GeocodeResult>> {
    let place = query.place.trim();
    if place.is_empty() || place.chars().count() > 255 {
        return Err(AppError::bad(
            "El lugar debe tener entre 1 y 255 caracteres",
        ));
    }
    let key = place_key(place);
    if key.chars().count() > 255 {
        return Err(AppError::bad(
            "El lugar normalizado supera los 255 caracteres",
        ));
    }
    Ok(Json(geocode(&s, &key, place).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_whitespace_and_case_for_cache_keys() {
        assert_eq!(place_key("  San   José,  España "), "san josé, españa");
    }

    #[test]
    fn prefers_city_then_falls_back_to_larger_regions() {
        let result = parse_place(NominatimPlace {
            lat: "36.72".into(),
            lon: "-4.42".into(),
            display_name: "Málaga, Andalucía, España".into(),
            address: Some(NominatimAddress {
                city: Some("Málaga".into()),
                town: None,
                village: None,
                municipality: None,
                county: None,
                state: Some("Andalucía".into()),
                country: Some("España".into()),
            }),
        })
        .unwrap();
        assert_eq!(result.city.as_deref(), Some("Málaga"));
        assert_eq!(result.latitude, Some(36.72));
    }
}
