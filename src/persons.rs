use crate::{auth::User, dates, error::{AppError, Result}, kinship, media, AppState};
use axum::{extract::{Path, State}, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{MySql, MySqlConnection, Transaction};

#[derive(Deserialize)]
pub struct ParentInput { id: i64, #[serde(default = "birth")] kind: String }
fn birth() -> String { "birth".into() }

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PersonRelation {
    Parent { person_id: i64, #[serde(default = "birth")] kind: String },
    Partner { person_id: i64 },
}

#[derive(Deserialize)]
pub struct PersonInput {
    #[serde(default)] given_name: String,
    #[serde(default)] surname: String,
    #[serde(default)] sex: String,
    #[serde(default)] birth_date: String,
    #[serde(default)] birth_place: String,
    #[serde(default)] deceased: bool,
    #[serde(default)] death_date: String,
    #[serde(default)] death_place: String,
    #[serde(default)] notes: String,
    #[serde(default)] parents: Vec<ParentInput>,
    #[serde(default)] relation: Option<PersonRelation>,
}

fn text(value: &str, max: usize, field: &str) -> Result<String> {
    let v = value.trim();
    if v.chars().count() > max { return Err(AppError::bad(format!("{field}: máximo {max} caracteres"))); }
    Ok(v.to_string())
}

fn date(value: &str, field: &str) -> Result<String> {
    // Se acepta sin cambios una fecha GEDCOM compleja que venga de una importación.
    let v = value.trim();
    if ["(", "BET ", "FROM ", "TO ", "CAL ", "EST ", "INT "].iter().any(|p| v.starts_with(p)) { return text(v, 60, field); }
    dates::parse(v).ok_or_else(|| AppError::bad(format!("{field} no válida. Ejemplos: 12/05/1890, 05/1890, 1890, h. 1890")))
}

/// Abre una transacción y bloquea el árbol: dos cambios simultáneos no pueden
/// crear entre ambos un ciclo de parentesco.
async fn begin(s: &AppState, user: &User, tree: i64) -> Result<Transaction<'static, MySql>> {
    let mut tx = s.db.begin().await?;
    sqlx::query("SELECT id FROM trees WHERE id = ? AND user_id = ? FOR UPDATE")
        .bind(tree).bind(user.id).fetch_optional(&mut *tx).await?.ok_or_else(AppError::not_found)?;
    Ok(tx)
}

async fn person_exists(db: &mut MySqlConnection, tree: i64, id: i64) -> Result<()> {
    sqlx::query("SELECT id FROM persons WHERE tree_id = ? AND id = ?")
        .bind(tree).bind(id).fetch_optional(db).await?.map(|_| ()).ok_or_else(AppError::not_found)
}

async fn save(tx: &mut MySqlConnection, tree: i64, id: Option<i64>, p: PersonInput) -> Result<i64> {
    if id.is_some() && p.relation.is_some() {
        return Err(AppError::bad("La relación contextual solo se admite al crear una persona"));
    }
    let given = text(&p.given_name, 150, "Nombre")?;
    let surname = text(&p.surname, 150, "Apellidos")?;
    if given.is_empty() && surname.is_empty() { return Err(AppError::bad("Indica al menos el nombre o los apellidos")); }
    let sex = match p.sex.as_str() { "M" => "M", "F" => "F", _ => "U" };
    let birth_date = date(&p.birth_date, "Fecha de nacimiento")?;
    let death_date = date(&p.death_date, "Fecha de defunción")?;
    let death_place = text(&p.death_place, 255, "Lugar de defunción")?;
    let deceased = p.deceased || !death_date.is_empty() || !death_place.is_empty();

    if p.parents.iter().filter(|x| x.kind == "birth").count() > 2 {
        return Err(AppError::bad("Como máximo dos progenitores biológicos"));
    }
    if let Some(relation) = &p.relation {
        match relation {
            PersonRelation::Parent { person_id, kind } => {
                person_exists(&mut *tx, tree, *person_id).await?;
                if kind != "adopted" {
                    let count: i64 = sqlx::query_scalar(
                        "SELECT COUNT(*) FROM parent_links WHERE tree_id = ? AND child_id = ? AND kind = 'birth'")
                        .bind(tree).bind(person_id).fetch_one(&mut *tx).await?;
                    if count >= 2 { return Err(AppError::bad("Como máximo dos progenitores biológicos")); }
                }
            }
            PersonRelation::Partner { person_id } => person_exists(&mut *tx, tree, *person_id).await?,
        }
    }

    let sql = if id.is_some() {
        "UPDATE persons SET given_name=?, surname=?, sex=?, birth_date=?, birth_place=?, deceased=?, death_date=?, death_place=?, notes=?
         WHERE tree_id=? AND id=?"
    } else {
        "INSERT INTO persons (given_name, surname, sex, birth_date, birth_place, deceased, death_date, death_place, notes, tree_id)
         VALUES (?,?,?,?,?,?,?,?,?,?)"
    };
    let mut q = sqlx::query(sql).bind(given).bind(surname).bind(sex).bind(birth_date)
        .bind(text(&p.birth_place, 255, "Lugar de nacimiento")?).bind(deceased).bind(death_date).bind(death_place)
        .bind(text(&p.notes, 10_000, "Notas")?).bind(tree);
    if let Some(id) = id { q = q.bind(id); }
    let done = q.execute(&mut *tx).await?;
    let id = id.unwrap_or_else(|| done.last_insert_id() as i64);

    sqlx::query("DELETE FROM parent_links WHERE tree_id = ? AND child_id = ?").bind(tree).bind(id).execute(&mut *tx).await?;
    let mut seen = Vec::new();
    for parent in &p.parents {
        if parent.id == id { return Err(AppError::bad("Una persona no puede ser su propio progenitor")); }
        if seen.contains(&parent.id) { return Err(AppError::bad("Progenitor repetido")); }
        seen.push(parent.id);
        person_exists(&mut *tx, tree, parent.id).await?;
        let kind = if parent.kind == "adopted" { "adopted" } else { "birth" };
        sqlx::query("INSERT INTO parent_links (tree_id, parent_id, child_id, kind) VALUES (?,?,?,?)")
            .bind(tree).bind(parent.id).bind(id).bind(kind).execute(&mut *tx).await?;
    }
    if let Some(relation) = &p.relation {
        match relation {
            PersonRelation::Parent { person_id, kind } => {
                let kind = if kind == "adopted" { "adopted" } else { "birth" };
                sqlx::query("INSERT INTO parent_links (tree_id, parent_id, child_id, kind) VALUES (?,?,?,?)")
                    .bind(tree).bind(id).bind(person_id).bind(kind).execute(&mut *tx).await?;
            }
            PersonRelation::Partner { person_id } => {
                sqlx::query("INSERT INTO unions (partner_a, partner_b, married, marriage_date, marriage_place, notes, tree_id)
                             VALUES (?, ?, FALSE, '', '', '', ?)")
                    .bind(person_id).bind(id).bind(tree).execute(&mut *tx).await?;
            }
        }
    }
    let links: Vec<(i64, i64)> = sqlx::query_as("SELECT parent_id, child_id FROM parent_links WHERE tree_id = ?")
        .bind(tree).fetch_all(&mut *tx).await?;
    kinship::ranks(&[], &links).map_err(AppError::bad)?;
    Ok(id)
}

pub async fn create_person(user: User, State(s): State<AppState>, Path(tree): Path<i64>, Json(p): Json<PersonInput>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    let id = save(&mut tx, tree, None, p).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_person(user: User, State(s): State<AppState>, Path((tree, id)): Path<(i64, i64)>, Json(p): Json<PersonInput>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    person_exists(&mut tx, tree, id).await?;
    save(&mut tx, tree, Some(id), p).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn delete_person(user: User, State(s): State<AppState>, Path((tree, id)): Path<(i64, i64)>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    person_exists(&mut tx, tree, id).await?;
    // Incluye las actas de matrimonio de sus uniones, que se borran en cascada.
    let files: Vec<String> = sqlx::query_scalar(
        "SELECT stored_name FROM media WHERE person_id = ? OR union_id IN (SELECT id FROM unions WHERE partner_a = ? OR partner_b = ?)")
        .bind(id).bind(id).bind(id).fetch_all(&mut *tx).await?;
    sqlx::query("DELETE FROM persons WHERE tree_id = ? AND id = ?").bind(tree).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    media::delete_files(&s, files.iter().map(String::as_str)).await;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct UnionInput {
    partner_a: i64, partner_b: i64,
    #[serde(default)] married: bool,
    #[serde(default)] marriage_date: String,
    #[serde(default)] marriage_place: String,
    #[serde(default)] notes: String,
}

async fn save_union(tx: &mut MySqlConnection, tree: i64, id: Option<i64>, u: UnionInput) -> Result<i64> {
    // No se restringe el parentesco entre los cónyuges: los casos de incesto son válidos.
    if u.partner_a == u.partner_b { return Err(AppError::bad("Elige dos personas distintas")); }
    person_exists(&mut *tx, tree, u.partner_a).await?;
    person_exists(&mut *tx, tree, u.partner_b).await?;
    let date = date(&u.marriage_date, "Fecha de matrimonio")?;
    let place = text(&u.marriage_place, 255, "Lugar de matrimonio")?;
    let married = u.married || !date.is_empty() || !place.is_empty();
    let sql = if id.is_some() {
        "UPDATE unions SET partner_a=?, partner_b=?, married=?, marriage_date=?, marriage_place=?, notes=? WHERE tree_id=? AND id=?"
    } else {
        "INSERT INTO unions (partner_a, partner_b, married, marriage_date, marriage_place, notes, tree_id) VALUES (?,?,?,?,?,?,?)"
    };
    let mut q = sqlx::query(sql).bind(u.partner_a).bind(u.partner_b).bind(married).bind(date).bind(place)
        .bind(text(&u.notes, 10_000, "Notas")?).bind(tree);
    if let Some(id) = id { q = q.bind(id); }
    let done = q.execute(tx).await?;
    Ok(id.unwrap_or_else(|| done.last_insert_id() as i64))
}

async fn union_exists(db: &mut MySqlConnection, tree: i64, id: i64) -> Result<()> {
    sqlx::query("SELECT id FROM unions WHERE tree_id = ? AND id = ?")
        .bind(tree).bind(id).fetch_optional(db).await?.map(|_| ()).ok_or_else(AppError::not_found)
}

pub async fn create_union(user: User, State(s): State<AppState>, Path(tree): Path<i64>, Json(u): Json<UnionInput>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    let id = save_union(&mut tx, tree, None, u).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_union(user: User, State(s): State<AppState>, Path((tree, id)): Path<(i64, i64)>, Json(u): Json<UnionInput>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    union_exists(&mut tx, tree, id).await?;
    save_union(&mut tx, tree, Some(id), u).await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn delete_union(user: User, State(s): State<AppState>, Path((tree, id)): Path<(i64, i64)>) -> Result<Json<Value>> {
    let mut tx = begin(&s, &user, tree).await?;
    union_exists(&mut tx, tree, id).await?;
    let files: Vec<String> = sqlx::query_scalar("SELECT stored_name FROM media WHERE union_id = ?").bind(id).fetch_all(&mut *tx).await?;
    sqlx::query("DELETE FROM unions WHERE tree_id = ? AND id = ?").bind(tree).bind(id).execute(&mut *tx).await?;
    tx.commit().await?;
    media::delete_files(&s, files.iter().map(String::as_str)).await;
    Ok(Json(json!({})))
}
