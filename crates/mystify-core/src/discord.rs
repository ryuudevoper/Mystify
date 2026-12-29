//! The permission to ask the Discord app on this computer who is talking. The listener gives it in
//! Discord itself, there is no secret in here, and it is kept like the session.
use crate::{error::SpotifyError, login, user_data};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const APP: &str = "1129062910979756185";
/// Reading who talks, and nothing that changes anything.
pub const SCOPES: [&str; 2] = ["rpc", "rpc.voice.read"];
const REDIRECT: &str = "http://127.0.0.1";
const TOKENS: &str = "https://discord.com/api/oauth2/token";

#[derive(Clone, Serialize, Deserialize)]
pub struct Permission {
    pub access_token: String,
    refresh_token: String,
    expires_at_ms: u64,
}

#[derive(Deserialize)]
struct Answer {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

fn path() -> PathBuf {
    user_data::data_dir().join("discord.json")
}

/// What only this app knows, and what Discord is told of it.
pub fn proof() -> Option<(String, String)> {
    let mut bytes = [0u8; 48];
    SystemRandom::new().fill(&mut bytes).ok()?;
    let verifier = URL_SAFE_NO_PAD.encode(bytes);
    let challenge = challenge(&verifier);
    Some((verifier, challenge))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

async fn ask(form: &[(&str, &str)]) -> Result<Permission, String> {
    let client = crate::proxy::client_builder().timeout(std::time::Duration::from_secs(20)).build().map_err(|e| e.to_string())?;
    let answer = client.post(TOKENS).form(form).send().await.map_err(|e| e.without_url().to_string())?;
    let status = answer.status();
    if !status.is_success() {
        let reason: serde_json::Value = answer.json().await.unwrap_or_default();
        return Err(format!("{} {}", status.as_u16(), reason["error"].as_str().unwrap_or_default()));
    }
    let a: Answer = answer.json().await.map_err(|e| e.without_url().to_string())?;
    let p = Permission {
        access_token: a.access_token,
        refresh_token: a.refresh_token,
        expires_at_ms: now_ms() + a.expires_in.saturating_sub(3600) * 1000,
    };
    login::write_private(&path(), &p).map_err(|e: SpotifyError| e.to_string())?;
    Ok(p)
}

/// Turns the code Discord gave after the listener agreed into the permission.
pub async fn agreed(code: &str, verifier: &str) -> Result<Permission, String> {
    ask(&[("grant_type", "authorization_code"), ("client_id", APP), ("code", code), ("code_verifier", verifier), ("redirect_uri", REDIRECT)]).await
}

pub fn has_permission() -> bool {
    path().exists()
}

/// The permission from before. `Ok(None)` if there is none any more.
pub async fn permission() -> Result<Option<Permission>, String> {
    let Ok((p, _)) = login::read_private::<Permission>(&path()) else { return Ok(None) };
    if p.expires_at_ms > now_ms() {
        return Ok(Some(p));
    }
    match ask(&[("grant_type", "refresh_token"), ("client_id", APP), ("refresh_token", &p.refresh_token)]).await {
        Ok(p) => Ok(Some(p)),
        // Refused, unlike a network that is not there.
        Err(e) if e.starts_with('4') => {
            forget();
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

pub fn forget() {
    let _ = std::fs::remove_file(path());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_proof_matches_the_standard() {
        // RFC 7636, appendix B.
        assert_eq!(challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let (verifier, _) = proof().unwrap();
        assert_eq!(verifier.len(), 64);
        assert_ne!(verifier, proof().unwrap().0);
    }
}
