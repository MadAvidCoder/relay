use argon2::{Argon2, PasswordHasher, PasswordVerifier, password_hash};
use relay_common::User;
use sqlx::{Error, PgPool};
use std::collections::HashMap;
use uuid::Uuid;

fn hash_password(password: &str) -> Result<String, password_hash::Error> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())?
        .to_string())
}

fn check_password(password: &str, hash: &str) -> Result<bool, password_hash::Error> {
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), hash)
        .is_ok())
}

pub async fn create_user(
    pool: &PgPool,
    username: String,
    display_name: String,
    password: &str,
) -> anyhow::Result<User> {
    let id = uuid::Uuid::now_v7();
    let hash = hash_password(password)?;
    sqlx::query!(
        "INSERT INTO users (id, username, display_name, hash) VALUES ($1, $2, $3, $4)",
        id,
        username,
        display_name,
        hash,
    )
    .execute(pool)
    .await?;
    Ok(User::new_with_id(id, username, display_name))
}

pub async fn get_users(pool: &PgPool) -> Result<HashMap<Uuid, String>, Error> {
    Ok(sqlx::query!("SELECT id, username FROM users")
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|u| (u.id, u.username))
        .collect())
}

pub async fn get_user_by_id(pool: &PgPool, user_id: uuid::Uuid) -> Result<Option<User>, Error> {
    let row = sqlx::query!(
        "SELECT id, username, display_name FROM users WHERE id = $1",
        user_id,
    )
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|r| User::new_with_id(r.id, r.username, r.display_name)))
}

pub async fn auth_user(
    pool: &PgPool,
    username: String,
    password: &str,
) -> anyhow::Result<(bool, Option<User>)> {
    let row = sqlx::query!(
        "SELECT id, username, display_name, hash FROM users WHERE username = $1",
        username,
    )
    .fetch_optional(pool)
    .await?;
    if let Some(x) = row {
        if check_password(password, &x.hash)? {
            Ok((
                true,
                Some(User::new_with_id(x.id, x.username, x.display_name)),
            ))
        } else {
            Ok((false, None))
        }
    } else {
        Ok((true, None))
    }
}

pub async fn update_user(pool: &PgPool, user: User) -> Result<(), Error> {
    let before = sqlx::query!(
        "SELECT username, display_name FROM users WHERE id = $1",
        user.id,
    )
    .fetch_optional(pool)
    .await?;
    if let Some(before) = before {
        if before.username != user.username || before.display_name != user.display_name {
            sqlx::query!(
                "UPDATE users SET username = $1, display_name = $2, updated_at = NOW() WHERE id = $3",
                user.username,
                user.display_name,
                user.id,
            )
            .execute(pool)
            .await?;
            Ok(())
        } else {
            Ok(())
        }
    } else {
        Err(Error::RowNotFound)
    }
}
