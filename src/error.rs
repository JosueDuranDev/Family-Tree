use axum::{http::StatusCode, response::{IntoResponse, Response}, Json};

#[derive(Debug)]
pub struct AppError(pub StatusCode, pub String);

pub type Result<T> = std::result::Result<T, AppError>;

impl AppError {
    pub fn bad(msg: impl Into<String>) -> Self { Self(StatusCode::BAD_REQUEST, msg.into()) }
    pub fn not_found() -> Self { Self(StatusCode::NOT_FOUND, "No encontrado".into()) }
    pub fn unauthorized() -> Self { Self(StatusCode::UNAUTHORIZED, "Inicia sesión".into()) }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

fn internal(e: impl std::fmt::Display) -> AppError {
    eprintln!("error interno: {e}");
    AppError(StatusCode::INTERNAL_SERVER_ERROR, "Error interno del servidor".into())
}

impl From<sqlx::Error> for AppError { fn from(e: sqlx::Error) -> Self { internal(e) } }
impl From<std::io::Error> for AppError { fn from(e: std::io::Error) -> Self { internal(e) } }
impl From<zip::result::ZipError> for AppError {
    fn from(e: zip::result::ZipError) -> Self { AppError::bad(format!("ZIP no válido: {e}")) }
}
impl From<axum::extract::multipart::MultipartError> for AppError {
    fn from(e: axum::extract::multipart::MultipartError) -> Self { AppError(e.status(), e.body_text()) }
}
