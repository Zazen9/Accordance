use super::{Session, TrpcError, error::invariant, roles, validation};
use crate::{db::now_millis, permissions, queries, schema, settings};
use argon2::password_hash::rand_core::{OsRng, RngCore};
use serde_json::{Map, Value, json};
use sqlx::Row;
use std::collections::HashMap;

type Result<T> = std::result::Result<T, TrpcError>;

fn object(input: &Option<Value>) -> Result<&Map<String, Value>> {
    input
        .as_ref()
        .and_then(Value::as_object)
        .ok_or_else(|| validation::invalid_type("object", input.as_ref(), json!([])))
}

fn number(input: &Map<String, Value>, key: &str) -> Result<Option<f64>> {
    input
        .get(key)
        .map(|value| {
            value
                .as_f64()
                .ok_or_else(|| validation::invalid_type("number", Some(value), json!([key])))
        })
        .transpose()
}

fn integer(value: f64, key: &str) -> Result<i64> {
    const MAX: i64 = 9_007_199_254_740_991;
    if value.fract() != 0.0 {
        return Err(validation::issue_error(json!({
            "expected": "int", "format": "safeint", "code": "invalid_type", "path": [key],
            "message": "Invalid input: expected int, received number"
        })));
    }
    if value.abs() > MAX as f64 {
        let (code, bound_key, bound, direction) = if value < 0.0 {
            (
                "too_small",
                "minimum",
                -MAX,
                "Too small: expected int to be >=",
            )
        } else {
            ("too_big", "maximum", MAX, "Too big: expected int to be <=")
        };
        return Err(validation::issue_error(json!({
            "code": code, (bound_key): bound, "note": "Integers must be within the safe integer range.",
            "origin": "int", "inclusive": true, "path": [key], "message": format!("{direction}{bound}"),
        })));
    }
    Ok(value as i64)
}

fn collect_issue<T>(issues: &mut validation::Issues, result: Result<T>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            issues.check(Err(error));
            None
        }
    }
}

async fn authorize(session: &Session) -> Result<()> {
    permissions::needs_permission(&session.state.pool, session.user.id, "MANAGE_INVITES").await
}

pub async fn add(session: &Session, input: Option<Value>) -> Result<Value> {
    let input = object(&input)?;
    let mut issues = validation::Issues::default();
    let max_uses = collect_issue(&mut issues, number(input, "maxUses"))
        .flatten()
        .unwrap_or(0.0);
    let max_uses_int = collect_issue(&mut issues, integer(max_uses, "maxUses"));
    if max_uses.fract() == 0.0 && !(0.0..=100.0).contains(&max_uses) {
        issues.check(Err(validation::size_error(
            "number",
            "maxUses",
            max_uses < 0.0,
            if max_uses < 0.0 { 0 } else { 100 },
        )));
    }
    let expires = if input.get("expiresAt").is_some_and(Value::is_null) {
        Ok(None)
    } else {
        number(input, "expiresAt")
            .and_then(|value| value.map(|v| integer(v, "expiresAt")).transpose())
    };
    let expires = collect_issue(&mut issues, expires);

    const CODE_PATTERN: &str = "/^[A-Za-z0-9_-]+$/";
    let mut code = None;
    if let Some(field) = input.get("code") {
        if let Some(value) = field.as_str() {
            code = Some(value);
            issues.check(validation::string_length("code", value, 4, 64));
            if value.is_empty()
                || !value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            {
                issues.check(Err(validation::regex_error(
                    "code",
                    CODE_PATTERN,
                    "Invalid invite code",
                )));
            }
        } else {
            issues.check(Err(validation::invalid_type(
                "string",
                Some(field),
                json!(["code"]),
            )));
        }
    }
    let role = collect_issue(&mut issues, number(input, "roleId"));
    issues.finish()?;

    authorize(session).await?;
    let state = &session.state;
    let actor = session.user.id;
    let role_id = if let Some(id) = role.flatten().filter(|id| *id != 0.0) {
        let role = if id.fract() == 0.0 && id > 0.0 && id < i64::MAX as f64 {
            roles::get_role(state, id as i64).await?
        } else {
            None
        }
        .ok_or_else(|| TrpcError::new("NOT_FOUND", "Role not found"))?;
        let id = id as i64;
        roles::assert_can_modify_owner_role(state, actor, id, "assign").await?;
        invariant(
            roles::has_all(state, actor, &roles::role_permissions(&role)).await?,
            "FORBIDDEN",
            "You cannot create an invite for a role with permissions that you do not have.",
        )?;
        Some(id)
    } else {
        None
    };

    let now = now_millis();
    let expires = expires.flatten().filter(|time| *time != 0);
    invariant(
        expires.is_none_or(|time| time > now),
        "BAD_REQUEST",
        "The expiration date must be in the future.",
    )?;
    let code = code.map(str::to_owned).unwrap_or_else(random_code);
    let row = sqlx::query(
        "INSERT INTO invites (code, creator_id, role_id, max_uses, expires_at, uses, created_at)
         VALUES (?, ?, ?, ?, ?, 0, ?) ON CONFLICT DO NOTHING RETURNING *",
    )
    .bind(code)
    .bind(actor)
    .bind(role_id)
    .bind(max_uses_int.filter(|max| *max != 0))
    .bind(expires)
    .bind(now)
    .fetch_optional(&state.pool)
    .await?
    .ok_or_else(|| TrpcError::new("CONFLICT", "An invite with this code already exists"))?;
    Ok(Value::Object(schema::row("invites", &row)))
}

fn random_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    std::iter::repeat_with(|| (OsRng.next_u32() & 255) as usize)
        .filter(|byte| *byte < 248)
        .take(24)
        .map(|byte| char::from(ALPHABET[byte % ALPHABET.len()]))
        .collect()
}

pub async fn delete(session: &Session, input: Option<Value>) -> Result<()> {
    let invite_id = number(object(&input)?, "inviteId")?
        .ok_or_else(|| validation::invalid_type("number", None, json!(["inviteId"])))?;
    authorize(session).await?;
    let result = sqlx::query("DELETE FROM invites WHERE id = ?")
        .bind(invite_id)
        .execute(&session.state.pool)
        .await?;
    invariant(result.rows_affected() != 0, "NOT_FOUND", "Invite not found")
}

pub async fn get_all(session: &Session) -> Result<Value> {
    authorize(session).await?;
    let state = &session.state;
    let settings = settings::get(state).await?;
    let users = queries::get_public_users(state, &settings)
        .await?
        .into_iter()
        .map(|mut user| {
            user.remove("_identity");
            (user["id"].as_i64().expect("public user id"), user)
        })
        .collect::<HashMap<_, _>>();
    let rows = sqlx::query(
        "SELECT i.*, r.id AS joined_role_id, r.name AS joined_role_name, r.color AS joined_role_color
         FROM invites i LEFT JOIN roles r ON r.id = i.role_id",
    ).fetch_all(&state.pool).await?;
    Ok(Value::Array(
        rows.iter()
            .filter_map(|row| {
                let creator = users.get(&row.get::<i64, _>("creator_id"))?;
                let role = row.get::<Option<i64>, _>("joined_role_id").map(|id| {
                    json!({
                        "id": id, "name": row.get::<String, _>("joined_role_name"),
                        "color": row.get::<String, _>("joined_role_color")
                    })
                });
                let mut invite = schema::row("invites", row);
                invite.insert("creator".into(), json!(creator));
                invite.insert("role".into(), json!(role));
                Some(Value::Object(invite))
            })
            .collect(),
    ))
}
