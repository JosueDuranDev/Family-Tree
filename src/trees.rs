use crate::{auth::User, dates, error::{AppError, Result}, kinship::Kinship, media, AppState};
use axum::{extract::{Path, State}, Json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::MySqlConnection;

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct Person {
    pub id: i64, pub given_name: String, pub surname: String, pub sex: String,
    pub birth_date: String, pub birth_place: String,
    pub deceased: bool, pub death_date: String, pub death_place: String, pub notes: String,
}

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct Link { pub parent_id: i64, pub child_id: i64, pub kind: String }

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct Union {
    pub id: i64, pub partner_a: i64, pub partner_b: i64, pub married: bool,
    pub marriage_date: String, pub marriage_place: String, pub notes: String,
}

#[derive(Serialize, sqlx::FromRow, Clone)]
pub struct Media {
    pub id: i64, pub person_id: Option<i64>, pub union_id: Option<i64>,
    pub kind: String, pub title: String, pub stored_name: String, pub mime: String,
}

pub struct Graph { pub persons: Vec<Person>, pub links: Vec<Link>, pub unions: Vec<Union>, pub media: Vec<Media> }

pub async fn load(db: &mut MySqlConnection, tree: i64) -> Result<Graph> {
    Ok(Graph {
        persons: sqlx::query_as("SELECT id, given_name, surname, sex, birth_date, birth_place, deceased, death_date, death_place, notes
                                 FROM persons WHERE tree_id = ? ORDER BY id").bind(tree).fetch_all(&mut *db).await?,
        links: sqlx::query_as("SELECT parent_id, child_id, kind FROM parent_links WHERE tree_id = ? ORDER BY child_id, parent_id")
            .bind(tree).fetch_all(&mut *db).await?,
        unions: sqlx::query_as("SELECT id, partner_a, partner_b, married, marriage_date, marriage_place, notes
                                FROM unions WHERE tree_id = ? ORDER BY id").bind(tree).fetch_all(&mut *db).await?,
        media: sqlx::query_as("SELECT id, person_id, union_id, kind, title, stored_name, mime FROM media WHERE tree_id = ? ORDER BY id")
            .bind(tree).fetch_all(&mut *db).await?,
    })
}

/// Comprueba que el árbol es del usuario. Responde 404 si no, para no revelar que existe.
pub async fn owned(db: &mut MySqlConnection, user: &User, tree: i64) -> Result<String> {
    sqlx::query_scalar("SELECT name FROM trees WHERE id = ? AND user_id = ?")
        .bind(tree).bind(user.id).fetch_optional(db).await?.ok_or_else(AppError::not_found)
}

#[derive(Deserialize)]
pub struct TreeName { name: String }

fn clean_name(name: &str) -> Result<&str> {
    let n = name.trim();
    if n.is_empty() || n.chars().count() > 200 { return Err(AppError::bad("Pon un nombre de 1 a 200 caracteres")); }
    Ok(n)
}

pub async fn list(user: User, State(s): State<AppState>) -> Result<Json<Value>> {
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT t.id, t.name, COUNT(p.id) FROM trees t LEFT JOIN persons p ON p.tree_id = t.id
         WHERE t.user_id = ? GROUP BY t.id, t.name ORDER BY t.name")
        .bind(user.id).fetch_all(&s.db).await?;
    Ok(Json(rows.into_iter().map(|(id, name, persons)| json!({ "id": id, "name": name, "persons": persons })).collect()))
}

pub async fn create(user: User, State(s): State<AppState>, Json(t): Json<TreeName>) -> Result<Json<Value>> {
    let id = sqlx::query("INSERT INTO trees (user_id, name) VALUES (?, ?)")
        .bind(user.id).bind(clean_name(&t.name)?).execute(&s.db).await?.last_insert_id();
    Ok(Json(json!({ "id": id })))
}

pub async fn rename(user: User, State(s): State<AppState>, Path(tree): Path<i64>, Json(t): Json<TreeName>) -> Result<Json<Value>> {
    owned(&mut *s.db.acquire().await?, &user, tree).await?;
    sqlx::query("UPDATE trees SET name = ? WHERE id = ?").bind(clean_name(&t.name)?).bind(tree).execute(&s.db).await?;
    Ok(Json(json!({})))
}

pub async fn remove(user: User, State(s): State<AppState>, Path(tree): Path<i64>) -> Result<Json<Value>> {
    let mut tx = s.db.begin().await?;
    owned(&mut tx, &user, tree).await?;
    let files = load(&mut tx, tree).await?.media;
    sqlx::query("DELETE FROM trees WHERE id = ?").bind(tree).execute(&mut *tx).await?;
    tx.commit().await?;
    media::delete_files(&s, files.iter().map(|m| m.stored_name.as_str())).await;
    Ok(Json(json!({})))
}

/// Árbol completo, con la consanguinidad ya calculada.
pub async fn show(user: User, State(s): State<AppState>, Path(tree): Path<i64>) -> Result<Json<Value>> {
    let mut tx = s.db.begin().await?;
    let name = owned(&mut tx, &user, tree).await?;
    let g = load(&mut tx, tree).await?;
    tx.commit().await?;

    let ids: Vec<i64> = g.persons.iter().map(|p| p.id).collect();
    let birth: Vec<(i64, i64)> = g.links.iter().filter(|l| l.kind == "birth").map(|l| (l.parent_id, l.child_id)).collect();
    let mut kin = Kinship::new(&ids, &birth).map_err(AppError::bad)?;

    let persons: Vec<Value> = g.persons.iter().map(|p| {
        let parents: Vec<i64> = birth.iter().filter(|(_, c)| *c == p.id).map(|(a, _)| *a).collect();
        let inbreeding = if parents.len() == 2 { kin.coefficient(parents[0], parents[1]) } else { 0.0 };
        let mut v = json!(p);
        v["birth_text"] = json!(dates::display(&p.birth_date));
        v["death_text"] = json!(dates::display(&p.death_date));
        v["inbreeding"] = json!(inbreeding);
        v
    }).collect();
    let unions: Vec<Value> = g.unions.iter().map(|u| {
        let mut v = json!(u);
        v["marriage_text"] = json!(dates::display(&u.marriage_date));
        v["kinship"] = json!(kin.describe(u.partner_a, u.partner_b));
        v
    }).collect();
    Ok(Json(json!({ "id": tree, "name": name, "persons": persons, "links": g.links, "unions": unions, "media": g.media })))
}
