//! Обмен OAuth2-кода на токен через официальный endpoint Discord.
//!
//! Это единственный сетевой запрос приложения за пределы компьютера:
//! он нужен, потому что код авторизации, выданный локальным RPC, обменивается
//! на токен только через `https://discord.com/api/oauth2/token`.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

const TOKEN_URL: &str = "https://discord.com/api/v10/oauth2/token";

/// Минимально необходимые scope: `rpc` (доступ к локальному RPC)
/// и `rpc.voice.read` (чтение голосовых настроек и состояния).
/// `rpc.voice.write` (переключение мута) — только если включено «переключать кликом».
pub fn scopes(write: bool) -> Vec<&'static str> {
    let mut s = vec!["rpc", "rpc.voice.read"];
    if write {
        s.push("rpc.voice.write");
    }
    s
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix-время истечения access_token (секунды).
    pub expires_at: u64,
    pub scope: String,
}

impl std::fmt::Debug for TokenSet {
    // Токены никогда не выводятся в логи.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenSet")
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl TokenSet {
    /// Истекает ли токен в ближайшие `margin_secs` секунд.
    pub fn expires_within(&self, margin_secs: u64) -> bool {
        now() + margin_secs >= self.expires_at
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
    scope: String,
}

#[derive(Deserialize)]
struct ErrorResponse {
    error: String,
    error_description: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

async fn post(form: &[(&str, &str)]) -> Result<TokenSet> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("obs-discord-mic-hud/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let resp = client
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .context("запрос к Discord OAuth2")?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        let detail = serde_json::from_str::<ErrorResponse>(&body)
            .map(|e| format!("{}: {}", e.error, e.error_description.unwrap_or_default()))
            .unwrap_or_else(|_| format!("HTTP {status}"));
        bail!("Discord OAuth2 отказал: {detail}");
    }
    let t: TokenResponse = serde_json::from_str(&body).context("разбор ответа OAuth2")?;
    Ok(TokenSet {
        access_token: t.access_token,
        refresh_token: t.refresh_token,
        expires_at: now() + t.expires_in,
        scope: t.scope,
    })
}

/// Обменять код из RPC `AUTHORIZE` на токены.
pub async fn exchange_code(
    client_id: &str,
    client_secret: &str,
    code: &str,
    redirect_uri: Option<&str>,
) -> Result<TokenSet> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("client_id", client_id),
        ("client_secret", client_secret),
    ];
    if let Some(r) = redirect_uri {
        form.push(("redirect_uri", r));
    }
    post(&form).await
}

/// Обновить токен по refresh_token.
pub async fn refresh(client_id: &str, client_secret: &str, refresh_token: &str) -> Result<TokenSet> {
    post(&[
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", client_id),
        ("client_secret", client_secret),
    ])
    .await
}
