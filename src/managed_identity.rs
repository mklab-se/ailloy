//! Azure managed identity tokens for Azure OpenAI and Microsoft Foundry
//! nodes running inside Azure (Container Apps, App Service, Functions, VMs),
//! where there is no `az login` and no key should be needed.
//!
//! Container Apps, App Service and Functions publish a local token endpoint
//! in `IDENTITY_ENDPOINT` with a secret in `IDENTITY_HEADER`; everywhere else
//! (VMs, AKS with pod identity) the Instance Metadata Service answers at a
//! fixed link-local address. A user-assigned identity is named by its client
//! id in `AZURE_CLIENT_ID`, the same variable the Azure SDKs read; without it
//! the system-assigned identity is used.
//!
//! Tokens are cached per process until five minutes before they expire.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Deserialize;

/// The audience every Azure AI resource (Azure OpenAI, Foundry) accepts.
pub const COGNITIVE_SERVICES: &str = "https://cognitiveservices.azure.com";

const IMDS: &str = "http://169.254.169.254/metadata/identity/oauth2/token";
const EARLY: u64 = 5 * 60;

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    /// Seconds since the epoch; a string on App Service, a number on IMDS
    /// in some versions.
    expires_on: serde_json::Value,
}

/// (resource, client id) to (token, expires at, seconds since the epoch).
type Cache = Mutex<HashMap<(String, String), (String, u64)>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn with_query(base: &str, query: &[(&str, &str)]) -> Result<reqwest::Url> {
    reqwest::Url::parse_with_params(base, query).context("invalid managed identity endpoint")
}

/// A token for `resource` from the managed identity of the process.
pub async fn token(resource: &str) -> Result<String> {
    let client_id = std::env::var("AZURE_CLIENT_ID")
        .ok()
        .filter(|s| !s.is_empty());
    let key = (resource.to_string(), client_id.clone().unwrap_or_default());
    if let Some((token, expires)) = cache().lock().unwrap_or_else(|p| p.into_inner()).get(&key)
        && *expires > now() + EARLY
    {
        return Ok(token.clone());
    }
    let endpoint = std::env::var("IDENTITY_ENDPOINT").ok();
    let header = std::env::var("IDENTITY_HEADER").ok();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let request = match (endpoint, header) {
        (Some(endpoint), Some(secret)) => {
            let mut query = vec![("resource", resource), ("api-version", "2019-08-01")];
            if let Some(id) = &client_id {
                query.push(("client_id", id));
            }
            http.get(with_query(&endpoint, &query)?)
                .header("X-IDENTITY-HEADER", secret)
        }
        _ => {
            let mut query = vec![("resource", resource), ("api-version", "2018-02-01")];
            if let Some(id) = &client_id {
                query.push(("client_id", id));
            }
            http.get(with_query(IMDS, &query)?)
                .header("Metadata", "true")
        }
    };
    let response = request.send().await.context(
        "No managed identity endpoint answered. Managed identity works only inside Azure; use azure_cli or an API key elsewhere.",
    )?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        anyhow::bail!(
            "Managed identity token request failed (HTTP {}): {}",
            status.as_u16(),
            body.chars().take(300).collect::<String>()
        );
    }
    let parsed: TokenResponse =
        serde_json::from_str(&body).context("Managed identity returned no token")?;
    let expires = match &parsed.expires_on {
        serde_json::Value::String(s) => s.parse().unwrap_or_default(),
        serde_json::Value::Number(n) => n.as_u64().unwrap_or_default(),
        _ => 0,
    };
    let expires = if expires == 0 { now() + 600 } else { expires };
    cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, (parsed.access_token.clone(), expires));
    Ok(parsed.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_is_read_as_string_or_number() {
        let a: TokenResponse =
            serde_json::from_str(r#"{"access_token":"t","expires_on":"1700000000"}"#).unwrap();
        let b: TokenResponse =
            serde_json::from_str(r#"{"access_token":"t","expires_on":1700000000}"#).unwrap();
        assert_eq!(a.expires_on.as_str(), Some("1700000000"));
        assert_eq!(b.expires_on.as_u64(), Some(1700000000));
    }
}
