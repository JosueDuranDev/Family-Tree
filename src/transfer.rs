use crate::{auth::User, error::{AppError, Result}, gedcom::{self, Owner, Parsed}, media, trees, AppState};
use axum::{extract::{Multipart, Path, Query, State}, http::header, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, io::{Cursor, Read, Write}};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

pub const MAX_IMPORT: usize = 100 * 1024 * 1024;
const MAX_GEDCOM: u64 = 20 * 1024 * 1024;
const MAX_UNPACKED: u64 = 300 * 1024 * 1024;

#[derive(Deserialize)]
pub struct ExportQuery { #[serde(default)] format: String }

pub async fn export(user: User, State(s): State<AppState>, Path(tree): Path<i64>, Query(q): Query<ExportQuery>) -> Result<impl IntoResponse> {
    let mut tx = s.db.begin().await?;
    let name = trees::owned(&mut tx, &user, tree).await?;
    let graph = trees::load(&mut tx, tree).await?;
    tx.commit().await?;

    let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let (data, mime, ext) = if q.format == "zip" {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        zip.start_file("arbol.ged", options)?;
        zip.write_all(gedcom::write(&graph, true).as_bytes())?;
        for m in &graph.media {
            let data = tokio::fs::read(s.upload_dir.join(&m.stored_name)).await?;
            zip.start_file(format!("media/{}", m.stored_name), options)?;
            zip.write_all(&data)?;
        }
        (zip.finish()?.into_inner(), "application/zip", "zip")
    } else {
        (gedcom::write(&graph, false).into_bytes(), "text/vnd.familysearch.gedcom; charset=utf-8", "ged")
    };
    Ok(([(header::CONTENT_TYPE, mime.to_string()),
         (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{base}.{ext}\""))], data))
}

/// Lee como mucho `max` bytes: el tamaño que declara un ZIP puede ser falso.
fn read_limited(reader: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take(max + 1).read_to_end(&mut data)?;
    if data.len() as u64 > max { return Err(AppError::bad("El archivo descomprimido es demasiado grande")); }
    Ok(data)
}

type Files = HashMap<usize, Vec<u8>>; // posición en `Parsed::media` -> contenido

fn unpack(bytes: Vec<u8>) -> Result<(Parsed, Files)> {
    let mut warnings = Vec::new();
    let mut zip = if bytes.starts_with(b"PK") { Some(ZipArchive::new(Cursor::new(bytes.clone()))?) } else { None };

    let (raw, base) = match zip.as_mut() {
        Some(z) => {
            if z.len() > 5000 { return Err(AppError::bad("El ZIP tiene demasiados archivos")); }
            let name = z.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).find(|n| n.to_lowercase().ends_with(".ged"))
                .ok_or_else(|| AppError::bad("El ZIP no contiene ningún archivo .ged"))?;
            let base = name.rfind('/').map_or(String::new(), |i| name[..=i].to_string());
            (read_limited(z.by_name(&name)?, MAX_GEDCOM)?, base)
        }
        None => (bytes, String::new()),
    };
    if raw.len() as u64 > MAX_GEDCOM { return Err(AppError::bad("El GEDCOM supera los 20 MB")); }
    let text = gedcom::decode(&raw, &mut warnings);
    let mut parsed = gedcom::parse(&text, warnings).map_err(AppError::bad)?;

    if parsed.media.len() > 5000 { return Err(AppError::bad("El archivo tiene demasiados adjuntos")); }
    let mut files = Files::new();
    let mut missing = 0;
    let mut total = 0u64;
    // Las rutas del ZIP solo sirven para buscar; nunca se usan como rutas en disco.
    let names: Vec<String> = zip.as_ref().map_or_else(Vec::new, |z| z.file_names().filter_map(|n| n.ok()).map(|n| n.into_owned()).collect());
    for (i, m) in parsed.media.iter().enumerate() {
        let wanted = m.path.replace('\\', "/").trim_start_matches("./").to_lowercase();
        let file_name = wanted.rsplit('/').next().unwrap_or("");
        let found = names.iter().find(|n| n.to_lowercase() == format!("{}{wanted}", base.to_lowercase()))
            .or_else(|| names.iter().find(|n| !file_name.is_empty() && n.to_lowercase().rsplit('/').next() == Some(file_name)));
        let data = match (found, zip.as_mut()) {
            (Some(n), Some(z)) => Some(read_limited(z.by_name(n)?, media::MAX_FILE as u64)?),
            _ => None,
        };
        // Se cuenta todo lo descomprimido, también lo que luego se descarta.
        total += data.as_ref().map_or(0, |d| d.len() as u64);
        if total > MAX_UNPACKED { return Err(AppError::bad("Los adjuntos descomprimidos superan los 300 MB")); }
        match data {
            Some(d) if media::sniff(&d).is_some() => {
                files.insert(i, d);
            }
            _ => missing += 1,
        }
    }
    if missing > 0 {
        parsed.warnings.push(format!("{missing} archivos adjuntos no se han importado (no están en el ZIP o su formato no se admite)."));
    }
    Ok((parsed, files))
}

async fn insert(s: &AppState, user: &User, name: &str, parsed: &Parsed, files: &Files, stored: &mut Vec<String>) -> Result<u64> {
    let mut tx = s.db.begin().await?;
    let tree = sqlx::query("INSERT INTO trees (user_id, name) VALUES (?, ?)")
        .bind(user.id).bind(name).execute(&mut *tx).await?.last_insert_id();
    let mut person_ids = Vec::new();
    for p in &parsed.persons {
        let r = sqlx::query("INSERT INTO persons (tree_id, given_name, surname, sex, birth_date, birth_place, deceased, death_date, death_place, notes)
                             VALUES (?,?,?,?,?,?,?,?,?,?)")
            .bind(tree).bind(&p.given_name).bind(&p.surname).bind(&p.sex).bind(&p.birth_date).bind(&p.birth_place)
            .bind(p.deceased).bind(&p.death_date).bind(&p.death_place).bind(&p.notes).execute(&mut *tx).await?;
        person_ids.push(r.last_insert_id());
    }
    for l in &parsed.links {
        sqlx::query("INSERT INTO parent_links (tree_id, parent_id, child_id, kind) VALUES (?,?,?,?)")
            .bind(tree).bind(person_ids[l.parent_id as usize]).bind(person_ids[l.child_id as usize]).bind(&l.kind)
            .execute(&mut *tx).await?;
    }
    let mut union_ids = Vec::new();
    for u in &parsed.unions {
        let r = sqlx::query("INSERT INTO unions (tree_id, partner_a, partner_b, married, marriage_date, marriage_place, notes) VALUES (?,?,?,?,?,?,?)")
            .bind(tree).bind(person_ids[u.partner_a as usize]).bind(person_ids[u.partner_b as usize]).bind(u.married)
            .bind(&u.marriage_date).bind(&u.marriage_place).bind(&u.notes).execute(&mut *tx).await?;
        union_ids.push(r.last_insert_id());
    }
    for (i, m) in parsed.media.iter().enumerate() {
        let Some(data) = files.get(&i) else { continue };
        let (file, mime) = media::store(s, data).await?;
        stored.push(file.clone());
        let (person, union) = match m.owner {
            Owner::Person(p) => (Some(person_ids[p]), None),
            Owner::Union(u) => (None, Some(union_ids[u])),
        };
        sqlx::query("INSERT INTO media (tree_id, person_id, union_id, kind, title, stored_name, mime, size_bytes) VALUES (?,?,?,?,?,?,?,?)")
            .bind(tree).bind(person).bind(union).bind(&m.kind).bind(&m.title).bind(file).bind(mime).bind(data.len() as i64)
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(tree)
}

/// Importa un .ged o un .zip como un árbol nuevo (nunca modifica los existentes).
pub async fn import(user: User, State(s): State<AppState>, mut form: Multipart) -> Result<Json<Value>> {
    let (mut data, mut name) = (None, String::new());
    while let Some(field) = form.next_field().await? {
        match field.name().unwrap_or("") {
            "file" => {
                if name.is_empty() {
                    name = field.file_name().and_then(|f| f.rsplit_once('.').map(|x| x.0.to_string())).unwrap_or_default();
                }
                data = Some(field.bytes().await?.to_vec());
            }
            "name" => { let n = field.text().await?; if !n.trim().is_empty() { name = n; } }
            _ => {}
        }
    }
    let data = data.ok_or_else(|| AppError::bad("Falta el archivo"))?;
    let mut name: String = name.trim().chars().take(200).collect();
    if name.is_empty() { name = "Árbol importado".into(); }

    let (parsed, files) = tokio::task::spawn_blocking(move || unpack(data)).await
        .map_err(|_| AppError::bad("No se pudo leer el archivo"))??;
    let mut stored = Vec::new();
    match insert(&s, &user, &name, &parsed, &files, &mut stored).await {
        Ok(tree) => Ok(Json(json!({ "id": tree, "persons": parsed.persons.len(), "files": stored.len(), "warnings": parsed.warnings }))),
        Err(e) => {
            media::delete_files(&s, stored.iter().map(String::as_str)).await;
            Err(e)
        }
    }
}
