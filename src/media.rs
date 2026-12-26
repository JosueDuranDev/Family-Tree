use crate::{auth::User, error::{AppError, Result}, trees, AppState};
use axum::{extract::{Multipart, Path, State}, http::header, response::IntoResponse, Json};
use serde_json::{json, Value};

pub const MAX_FILE: usize = 15 * 1024 * 1024;

/// El tipo se decide por el contenido, nunca por el nombre ni por lo que diga el navegador.
/// No se admite SVG porque puede contener scripts.
pub fn sniff(data: &[u8]) -> Option<(&'static str, &'static str)> {
    if data.starts_with(&[0xFF, 0xD8, 0xFF]) { Some(("image/jpeg", "jpg")) }
    else if data.starts_with(b"\x89PNG\r\n\x1a\n") { Some(("image/png", "png")) }
    else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") { Some(("image/gif", "gif")) }
    else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" { Some(("image/webp", "webp")) }
    else if data.starts_with(b"%PDF-") { Some(("application/pdf", "pdf")) }
    else { None }
}

pub async fn store(s: &AppState, data: &[u8]) -> Result<(String, &'static str)> {
    if data.len() > MAX_FILE { return Err(AppError::bad("Cada archivo puede ocupar 15 MB como máximo")); }
    let (mime, ext) = sniff(data).ok_or_else(|| AppError::bad("Formato no admitido: usa JPG, PNG, GIF, WEBP o PDF"))?;
    let name = format!("{}.{ext}", uuid::Uuid::new_v4().simple());
    tokio::fs::write(s.upload_dir.join(&name), data).await?;
    Ok((name, mime))
}

pub async fn delete_files<'a>(s: &AppState, names: impl Iterator<Item = &'a str>) {
    for n in names { let _ = tokio::fs::remove_file(s.upload_dir.join(n)).await; }
}

pub async fn upload(user: User, State(s): State<AppState>, Path(tree): Path<i64>, mut form: Multipart) -> Result<Json<Value>> {
    trees::owned(&mut *s.db.acquire().await?, &user, tree).await?;
    let (mut data, mut kind, mut title, mut person, mut union) = (None, String::from("photo"), String::new(), None::<i64>, None::<i64>);
    while let Some(field) = form.next_field().await? {
        match field.name().unwrap_or("") {
            "file" => data = Some(field.bytes().await?),
            "kind" => kind = field.text().await?,
            "title" => title = field.text().await?.trim().chars().take(255).collect(),
            "person_id" => person = field.text().await?.parse().ok(),
            "union_id" => union = field.text().await?.parse().ok(),
            _ => {}
        }
    }
    let data = data.ok_or_else(|| AppError::bad("Falta el archivo"))?;
    if !["photo", "birth_cert", "marriage_cert", "death_cert", "other"].contains(&kind.as_str()) {
        return Err(AppError::bad("Tipo de documento no válido"));
    }
    if person.is_some() == union.is_some() { return Err(AppError::bad("Indica una persona o una pareja")); }
    let (sql, target) = match person {
        Some(p) => ("SELECT id FROM persons WHERE tree_id = ? AND id = ?", p),
        None => ("SELECT id FROM unions WHERE tree_id = ? AND id = ?", union.unwrap()),
    };
    sqlx::query(sql)
        .bind(tree).bind(target).fetch_optional(&s.db).await?.ok_or_else(AppError::not_found)?;

    let (name, mime) = store(&s, &data).await?;
    let done = sqlx::query("INSERT INTO media (tree_id, person_id, union_id, kind, title, stored_name, mime, size_bytes) VALUES (?,?,?,?,?,?,?,?)")
        .bind(tree).bind(person).bind(union).bind(kind).bind(title).bind(&name).bind(mime).bind(data.len() as i64)
        .execute(&s.db).await;
    match done {
        Ok(r) => Ok(Json(json!({ "id": r.last_insert_id() }))),
        Err(e) => { delete_files(&s, std::iter::once(name.as_str())).await; Err(e.into()) }
    }
}

pub async fn download(user: User, State(s): State<AppState>, Path(id): Path<i64>) -> Result<impl IntoResponse> {
    let (name, mime): (String, String) = sqlx::query_as(
        "SELECT m.stored_name, m.mime FROM media m JOIN trees t ON t.id = m.tree_id WHERE m.id = ? AND t.user_id = ?")
        .bind(id).bind(user.id).fetch_optional(&s.db).await?.ok_or_else(AppError::not_found)?;
    let data = tokio::fs::read(s.upload_dir.join(name)).await?;
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "private, max-age=3600".to_string())], data))
}

pub async fn remove(user: User, State(s): State<AppState>, Path((tree, id)): Path<(i64, i64)>) -> Result<Json<Value>> {
    trees::owned(&mut *s.db.acquire().await?, &user, tree).await?;
    let name: String = sqlx::query_scalar("SELECT stored_name FROM media WHERE id = ? AND tree_id = ?")
        .bind(id).bind(tree).fetch_optional(&s.db).await?.ok_or_else(AppError::not_found)?;
    sqlx::query("DELETE FROM media WHERE id = ?").bind(id).execute(&s.db).await?;
    delete_files(&s, std::iter::once(name.as_str())).await;
    Ok(Json(json!({})))
}
