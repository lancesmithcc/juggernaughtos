//! The business's people: saved once (name, role, contact details), then used for
//! every email signature and business card, from the Brand page or from chat.

use crate::api::PersonView;
use jugg_db::sqlx;
use serde_json::json;

const MAX_PEOPLE: i64 = 200;

fn field(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control()).take(n).collect()
}

/// Checked and trimmed; a name is required, an email must look like one.
pub fn clean(p: &PersonView) -> Result<PersonView, String> {
    let out = PersonView {
        id: p.id.clone(),
        name: field(&p.name, 80),
        role: field(&p.role, 80),
        email: field(&p.email, 120),
        phone: field(&p.phone, 40),
        website: field(&p.website, 120),
        address: field(&p.address, 160),
    };
    if out.name.is_empty() {
        return Err("Add the person's name.".into());
    }
    if !out.email.is_empty() && !(out.email.contains('@') && out.email.contains('.') && !out.email.contains(' ')) {
        return Err(format!("“{}” doesn't look like an email address.", out.email));
    }
    Ok(out)
}

pub async fn list(pool: &sqlx::SqlitePool) -> Vec<PersonView> {
    let rows: Vec<(String, String, String, String, String, String, String)> =
        sqlx::query_as("SELECT id, name, role, email, phone, website, address FROM people ORDER BY created_at, name").fetch_all(pool).await.unwrap_or_default();
    rows.into_iter().map(|(id, name, role, email, phone, website, address)| PersonView { id, name, role, email, phone, website, address }).collect()
}

/// A person by id, or by name (case-insensitive, then a unique first-name match).
pub async fn find(pool: &sqlx::SqlitePool, who: &str) -> Option<PersonView> {
    let who = who.trim();
    let all = list(pool).await;
    if let Some(p) = all.iter().find(|p| p.id == who || p.name.eq_ignore_ascii_case(who)) {
        return Some(p.clone());
    }
    let first: Vec<&PersonView> = all.iter().filter(|p| p.name.split_whitespace().next().is_some_and(|f| f.eq_ignore_ascii_case(who))).collect();
    (first.len() == 1).then(|| first[0].clone())
}

/// Add or update (by id, or by the same name) a person. Returns the saved row.
pub async fn save(pool: &sqlx::SqlitePool, signer: Option<&jugg_crypto::Signer>, actor: &str, p: &PersonView) -> Result<PersonView, String> {
    let mut p = clean(p)?;
    if p.id.is_empty() {
        if let Some(existing) = find(pool, &p.name).await.filter(|e| e.name.eq_ignore_ascii_case(&p.name)) {
            p.id = existing.id;
        }
    }
    let now = jugg_core::now_unix();
    if p.id.is_empty() {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM people").fetch_one(pool).await.map_err(|e| e.to_string())?;
        if n >= MAX_PEOPLE {
            return Err(format!("Up to {MAX_PEOPLE} people."));
        }
        p.id = jugg_core::new_id();
        sqlx::query("INSERT INTO people (id, name, role, email, phone, website, address, created_at, updated_at) VALUES (?,?,?,?,?,?,?,?,?)")
            .bind(&p.id).bind(&p.name).bind(&p.role).bind(&p.email).bind(&p.phone).bind(&p.website).bind(&p.address).bind(now).bind(now)
            .execute(pool).await.map_err(|e| e.to_string())?;
    } else {
        let n = sqlx::query("UPDATE people SET name = ?, role = ?, email = ?, phone = ?, website = ?, address = ?, updated_at = ? WHERE id = ?")
            .bind(&p.name).bind(&p.role).bind(&p.email).bind(&p.phone).bind(&p.website).bind(&p.address).bind(now).bind(&p.id)
            .execute(pool).await.map_err(|e| e.to_string())?.rows_affected();
        if n == 0 {
            return Err("That person is no longer saved.".into());
        }
    }
    // Names only in the audit log: contact details stay out of it.
    let _ = jugg_db::audit::append(pool, signer, actor, "people.saved", &json!({ "id": p.id })).await;
    Ok(p)
}

pub async fn remove(pool: &sqlx::SqlitePool, signer: Option<&jugg_crypto::Signer>, actor: &str, id: &str) -> Result<(), String> {
    let n = sqlx::query("DELETE FROM people WHERE id = ?").bind(id).execute(pool).await.map_err(|e| e.to_string())?.rows_affected();
    if n == 0 {
        return Err("That person is no longer saved.".into());
    }
    let _ = jugg_db::audit::append(pool, signer, actor, "people.removed", &json!({ "id": id })).await;
    Ok(())
}

/// Fill a signature or card request from a saved person: the tool's own fields
/// win, the person's details fill the gaps.
pub async fn fill(pool: &sqlx::SqlitePool, args: &mut serde_json::Value) -> Result<(), String> {
    let Some(who) = args["person"].as_str().map(str::to_string).filter(|w| !w.trim().is_empty()) else { return Ok(()) };
    let p = find(pool, &who).await.ok_or_else(|| format!("No saved person called “{who}”. Save them first (save_person), or pass their details."))?;
    for (key, value) in [("name", &p.name), ("title", &p.role), ("email", &p.email), ("phone", &p.phone), ("website", &p.website), ("address", &p.address)] {
        if args[key].as_str().map(str::trim).unwrap_or_default().is_empty() && !value.is_empty() {
            args[key] = json!(value);
        }
    }
    if let Some(o) = args.as_object_mut() {
        o.remove("person");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_need_a_name_and_a_real_email() {
        let p = PersonView { name: "  Dave Dill ".into(), email: "dave@dilly.ca".into(), ..Default::default() };
        assert_eq!(clean(&p).unwrap().name, "Dave Dill");
        assert!(clean(&PersonView::default()).is_err());
        assert!(clean(&PersonView { name: "A".into(), email: "not an email".into(), ..Default::default() }).is_err());
    }
}
