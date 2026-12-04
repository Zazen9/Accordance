//! Tokens and passwords, compatible with the reference server: HS256 JWTs signed with the
//! settings' `secret_token`, carrying `userId` and `tokenVersion`, valid for 30 days
//! (`helpers/sign-token.ts`); argon2 PHC hashes as Bun writes them, with the legacy
//! unsalted SHA-256 hex hashes upgraded on sign-in (`http/login.ts`).

use argon2::{
    Argon2, PasswordHash, PasswordHasher, PasswordVerifier,
    password_hash::{
        SaltString,
        rand_core::{OsRng, RngCore},
    },
};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const TOKEN_LIFETIME_SECONDS: i64 = 30 * 24 * 60 * 60;

pub fn generate_signing_secret() -> String {
    let mut bytes = [0_u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claims {
    pub user_id: i64,
    /// tokens from before token versions count as version 0
    #[serde(default)]
    pub token_version: i64,
    pub iat: i64,
    pub exp: i64,
}

pub fn sign_token(secret: &str, user_id: i64, token_version: i64) -> Result<String, String> {
    sign_token_for(secret, user_id, token_version, TOKEN_LIFETIME_SECONDS)
}

pub fn sign_token_for(
    secret: &str,
    user_id: i64,
    token_version: i64,
    lifetime: i64,
) -> Result<String, String> {
    let iat = crate::db::now_millis() / 1000;
    let claims = Claims {
        user_id,
        token_version,
        iat,
        exp: iat + lifetime,
    };

    jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|error| error.to_string())
}

/// the claims of a token this server signed and that has not expired; pinned to HS256
pub fn verify_token(secret: &str, token: &str) -> Option<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.leeway = 0;
    validation.set_required_spec_claims(&["exp"]);

    jsonwebtoken::decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .ok()
    .map(|data| data.claims)
}

/// argon2id with Bun's defaults (64 MiB, 2 passes, 1 lane), so hashes are the same kind
/// the reference server writes
fn argon2() -> Argon2<'static> {
    Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        argon2::Params::new(65536, 2, 1, None).expect("valid argon2 parameters"),
    )
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);

    argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| error.to_string())
}

pub fn verify_argon2(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        argon2()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// constant time over the length of `a`, as `helpers/safe-compare.ts`
pub fn safe_compare(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut difference = a.len() ^ b.len();

    for (index, byte) in a.iter().enumerate() {
        difference |= usize::from(byte ^ b.get(index).copied().unwrap_or(0));
    }

    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_and_verifies() {
        let token = sign_token("secret", 3, 1).unwrap();
        let claims = verify_token("secret", &token).unwrap();

        assert_eq!((claims.user_id, claims.token_version), (3, 1));
        assert_eq!(claims.exp - claims.iat, TOKEN_LIFETIME_SECONDS);
        assert!(verify_token("other", &token).is_none());
    }

    #[test]
    fn hashes_and_verifies_passwords() {
        let hash = hash_password("password123").unwrap();

        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_argon2("password123", &hash));
        assert!(!verify_argon2("wrong", &hash));
    }

    /// a hash written by `Bun.password.hash("password123")`
    #[test]
    fn verifies_a_bun_hash() {
        let bun = "$argon2id$v=19$m=65536,t=2,p=1$noJmdE2p2OlB33GZAExx510q+tU8KKZmrZopYc9N08A$+sMXS0c1ahAXlbWkrYS6E3oKWFinoHsPL/kgNuk9I3k";
        assert!(verify_argon2("password123", bun));
    }

    #[test]
    fn compares() {
        assert!(safe_compare("abc", "abc"));
        assert!(!safe_compare("abc", "abd"));
        assert!(!safe_compare("abc", "ab"));
    }
}
