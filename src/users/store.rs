//! 用户存储层

use crate::error::GaggleError;
use crate::users::types::*;
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::Utc;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use sqlx::Row;
use uuid::Uuid;

pub struct UserStore {
    db: PgPool,
}

impl UserStore {
    pub async fn new(database_url: &str) -> Result<Self, GaggleError> {
        let db = sqlx::postgres::PgPoolOptions::new()
            .max_connections(5)
            .connect(database_url)
            .await?;

        sqlx::query(
            "CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                email TEXT NOT NULL UNIQUE,
                password_hash TEXT NOT NULL,
                display_name TEXT NOT NULL,
                api_key TEXT NOT NULL UNIQUE,
                api_secret_hash TEXT NOT NULL,
                created_at BIGINT NOT NULL
            )",
        )
        .execute(&db)
        .await?;

        sqlx::query("CREATE INDEX IF NOT EXISTS idx_users_api_key ON users(api_key)")
            .execute(&db)
            .await?;

        Ok(Self { db })
    }

    /// 注册新用户
    pub async fn register(
        &self,
        req: UserRegisterRequest,
    ) -> Result<UserRegisterResponse, GaggleError> {
        let id = Uuid::new_v4().to_string();
        let api_key = format!("usr_{}", Uuid::new_v4().to_string().replace("-", ""));
        let api_secret = format!("uss_{}", Uuid::new_v4().to_string().replace("-", ""));
        let api_secret_hash = hash_secret(&api_secret);
        let password_hash = hash_password(&req.password)?;
        let created_at = Utc::now().timestamp();

        sqlx::query(
            "INSERT INTO users (id, email, password_hash, display_name, api_key, api_secret_hash, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&id)
        .bind(&req.email)
        .bind(&password_hash)
        .bind(&req.display_name)
        .bind(&api_key)
        .bind(&api_secret_hash)
        .bind(created_at)
        .execute(&self.db)
        .await
        .map_err(|e| {
            // Postgres unique violation error code
            if let sqlx::Error::Database(ref db_err) = e {
                if db_err.code().as_deref() == Some("23505") {
                    return GaggleError::ValidationError("Email already registered".to_string());
                }
            }
            GaggleError::from(e)
        })?;

        Ok(UserRegisterResponse {
            id,
            email: req.email,
            display_name: req.display_name,
            api_key,
            api_secret,
        })
    }

    /// 用户登录
    pub async fn login(&self, req: UserLoginRequest) -> Result<UserLoginResponse, GaggleError> {
        let result = sqlx::query(
            "SELECT password_hash, api_key FROM users WHERE email = $1",
        )
        .bind(&req.email)
        .fetch_optional(&self.db)
        .await?;

        match result {
            Some(row) => {
                let pw_hash: String = row.get("password_hash");
                let api_key: String = row.get("api_key");
                if verify_password(&req.password, &pw_hash)? {
                    Ok(UserLoginResponse { api_key })
                } else {
                    Err(GaggleError::Unauthorized("Invalid credentials".to_string()))
                }
            }
            None => Err(GaggleError::Unauthorized("Invalid credentials".to_string())),
        }
    }

    /// 通过 API Key 获取用户
    pub async fn get_by_api_key(&self, api_key: &str) -> Result<Option<User>, GaggleError> {
        let result = sqlx::query(
            "SELECT id, email, password_hash, display_name, api_key, api_secret_hash, created_at
             FROM users WHERE api_key = $1",
        )
        .bind(api_key)
        .fetch_optional(&self.db)
        .await?;

        Ok(result.map(|row| User {
            id: row.get("id"),
            email: row.get("email"),
            password_hash: row.get("password_hash"),
            display_name: row.get("display_name"),
            api_key: row.get("api_key"),
            api_secret_hash: row.get("api_secret_hash"),
            created_at: row.get("created_at"),
        }))
    }

    /// 通过 ID 获取用户
    pub async fn get_by_id(&self, id: &str) -> Result<Option<User>, GaggleError> {
        let result = sqlx::query(
            "SELECT id, email, password_hash, display_name, api_key, api_secret_hash, created_at
             FROM users WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.db)
        .await?;

        Ok(result.map(|row| User {
            id: row.get("id"),
            email: row.get("email"),
            password_hash: row.get("password_hash"),
            display_name: row.get("display_name"),
            api_key: row.get("api_key"),
            api_secret_hash: row.get("api_secret_hash"),
            created_at: row.get("created_at"),
        }))
    }
}

/// Argon2 密码哈希
fn hash_password(password: &str) -> Result<String, GaggleError> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    let hash = argon2
        .hash_password(password.as_bytes(), &salt)
        .map_err(|e| GaggleError::Internal(format!("Password hash failed: {}", e)))?;
    Ok(hash.to_string())
}

/// 验证密码
fn verify_password(password: &str, hash: &str) -> Result<bool, GaggleError> {
    let parsed = PasswordHash::new(hash)
        .map_err(|e| GaggleError::Internal(format!("Invalid hash format: {}", e)))?;
    Ok(Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok())
}

/// SHA-256 哈希（用于 API Secret）
fn hash_secret(secret: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret.as_bytes());
    format!("{:x}", hasher.finalize())
}
