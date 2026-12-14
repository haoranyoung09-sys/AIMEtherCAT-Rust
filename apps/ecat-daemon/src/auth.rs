//! Mandatory Bearer-style session authentication for `ecat-daemon`.
//!
//! Enforces the repository security policy:
//! - Never hardcodes secrets or allows unauthenticated control access.
//! - Rejects empty or short tokens (< 16 characters).
//! - Uses constant-time comparison to avoid timing side-channels.
//! - Supports OS-entropy ephemeral token generation written to an ignored runtime path (e.g. `.run/`).

use std::fs;
use std::path::Path;

use thiserror::Error;

/// Minimum allowed token length (16 ASCII chars / 64+ bits of entropy).
pub const MIN_TOKEN_LEN: usize = 16;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("missing auth token: set environment variable '{env_var}' or pass --ephemeral-token-file")]
    MissingToken { env_var: String },
    #[error("auth token is too short ({len} chars; minimum is {MIN_TOKEN_LEN} chars)")]
    TokenTooShort { len: usize },
    #[error("failed to generate OS random bytes: {0}")]
    RandomFailed(String),
    #[error("failed to write ephemeral token file: {0}")]
    Io(#[from] std::io::Error),
}

/// Validated runtime authentication token (never logged in plaintext).
#[derive(Clone)]
pub struct AuthToken {
    bytes: Vec<u8>,
}

impl AuthToken {
    /// Construct from a user-provided secret string after enforcing minimum length.
    pub fn from_secret(secret: &str) -> Result<Self, AuthError> {
        let trimmed = secret.trim();
        if trimmed.len() < MIN_TOKEN_LEN {
            return Err(AuthError::TokenTooShort { len: trimmed.len() });
        }
        Ok(Self {
            bytes: trimmed.as_bytes().to_vec(),
        })
    }

    /// Load token from environment variable `env_var`.
    pub fn from_env(env_var: &str) -> Result<Self, AuthError> {
        let val = std::env::var(env_var).map_err(|_| AuthError::MissingToken {
            env_var: env_var.to_string(),
        })?;
        Self::from_secret(&val)
    }

    /// Generate a cryptographically random 256-bit (64 hex char) ephemeral token using OS entropy,
    /// write it to `token_file`, and return the validated [`AuthToken`].
    pub fn generate_ephemeral(token_file: &Path) -> Result<Self, AuthError> {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).map_err(|e| AuthError::RandomFailed(e.to_string()))?;

        let mut hex = String::with_capacity(64);
        for b in raw {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{b:02x}");
        }

        if let Some(parent) = token_file.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        fs::write(token_file, format!("{hex}\n"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(token_file, fs::Permissions::from_mode(0o600))?;
        }

        Self::from_secret(&hex)
    }

    /// Constant-time token verification.
    pub fn verify(&self, candidate: &str) -> bool {
        let cand = candidate.trim().as_bytes();
        let expected = self.bytes.as_slice();
        if cand.len() != expected.len() {
            return false;
        }
        let mut diff = 0u8;
        for (&a, &b) in expected.iter().zip(cand.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}

impl std::fmt::Debug for AuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AuthToken([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_short_tokens_and_verifies_constant_time() {
        assert!(matches!(
            AuthToken::from_secret("short"),
            Err(AuthError::TokenTooShort { .. })
        ));
        let tok = AuthToken::from_secret("0123456789abcdef_secret").unwrap();
        assert!(tok.verify("0123456789abcdef_secret"));
        assert!(!tok.verify("0123456789abcdef_secrex"));
        assert!(!tok.verify("wrong"));
        assert_eq!(format!("{tok:?}"), "AuthToken([REDACTED])");
    }
}
