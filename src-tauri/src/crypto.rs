use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use argon2::Argon2;
use rand::RngCore;
use std::fs;
use std::path::Path;
use thiserror::Error;

/// File header format for Easy2Backup encrypted files:
/// [8 bytes magic "E2BENC01"][16 bytes salt][12 bytes nonce][ciphertext + 16-byte GCM tag]
const MAGIC: &[u8; 8] = b"E2BENC01";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Encryption failed")]
    Encrypt,
    #[error("Decryption failed (wrong password or corrupted file)")]
    Decrypt,
    #[error("Invalid encrypted file format")]
    InvalidFormat,
    #[error("Key derivation failed")]
    Kdf,
}

fn derive_key(password: &str, salt: &[u8; SALT_LEN]) -> Result<[u8; 32], CryptoError> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|_| CryptoError::Kdf)?;
    Ok(key)
}

pub fn encrypt_bytes(plaintext: &[u8], password: &str) -> Result<Vec<u8>, CryptoError> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    let mut rng = rand::thread_rng();
    rng.fill_bytes(&mut salt);
    rng.fill_bytes(&mut nonce_bytes);

    let key = derive_key(password, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| CryptoError::Encrypt)?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| CryptoError::Encrypt)?;

    let mut out = Vec::with_capacity(MAGIC.len() + SALT_LEN + NONCE_LEN + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn decrypt_bytes(data: &[u8], password: &str) -> Result<Vec<u8>, CryptoError> {
    let header_len = MAGIC.len() + SALT_LEN + NONCE_LEN;
    if data.len() < header_len || &data[..MAGIC.len()] != MAGIC {
        return Err(CryptoError::InvalidFormat);
    }

    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&data[MAGIC.len()..MAGIC.len() + SALT_LEN]);

    let nonce_start = MAGIC.len() + SALT_LEN;
    let nonce_bytes = &data[nonce_start..nonce_start + NONCE_LEN];
    let ciphertext = &data[header_len..];

    let key = derive_key(password, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| CryptoError::Decrypt)?;
    let nonce = Nonce::from_slice(nonce_bytes);

    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| CryptoError::Decrypt)
}

pub fn encrypt_file(src: &Path, dst: &Path, password: &str) -> Result<u64, CryptoError> {
    let plaintext = fs::read(src)?;
    let encrypted = encrypt_bytes(&plaintext, password)?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(dst, &encrypted)?;
    Ok(encrypted.len() as u64)
}

pub fn decrypt_file(src: &Path, dst: &Path, password: &str) -> Result<u64, CryptoError> {
    let encrypted = fs::read(src)?;
    let plaintext = decrypt_bytes(&encrypted, password)?;
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(dst, &plaintext)?;
    Ok(plaintext.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encryption_and_wrong_password() {
        let payload = b"Easy2Backup AES-256-GCM test payload";
        let encrypted = encrypt_bytes(payload, "s3cr3t!").unwrap();
        assert_ne!(encrypted, payload);

        let decrypted = decrypt_bytes(&encrypted, "s3cr3t!").unwrap();
        assert_eq!(decrypted, payload);

        let err = decrypt_bytes(&encrypted, "wrong-password");
        assert!(err.is_err());
    }
}
