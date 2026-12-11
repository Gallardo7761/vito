use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use serenity::all::Context;
use serenity::prelude::TypeMapKey;
use tokio::sync::Mutex;
use vito_core::error::SpotifyError;
use vito_core::music::spotify::{self, SpotifyEntity, SpotifyKind, SpotifyLink};

use crate::commands::CommandResult;

const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const SEARCH_URL: &str = "https://api.spotify.com/v1/search";
const USER_AGENT: &str = "Mozilla/5.0 (compatible; vito-discord)";
const TOKEN_MARGIN: Duration = Duration::from_secs(60);

pub struct Spotify {
    http: reqwest::Client,
    credentials: Option<(String, String)>,
    token: Mutex<Option<(String, Instant)>>,
}

pub struct SpotifyKey;

impl TypeMapKey for SpotifyKey {
    type Value = Arc<Spotify>;
}

pub async fn get(ctx: &Context) -> CommandResult<Arc<Spotify>> {
    ctx.data
        .read()
        .await
        .get::<SpotifyKey>()
        .cloned()
        .ok_or_else(|| "Spotify client not in the TypeMap".into())
}

impl Spotify {
    pub fn from_env(http: reqwest::Client) -> Self {
        let var = |name| {
            dotenvy::var(name)
                .ok()
                .filter(|v: &String| !v.trim().is_empty())
        };
        let credentials = var("SPOTIFY_CLIENT_ID").zip(var("SPOTIFY_CLIENT_SECRET"));
        Self {
            http,
            credentials,
            token: Mutex::new(None),
        }
    }

    pub fn can_search(&self) -> bool {
        self.credentials.is_some()
    }

    pub async fn entity(
        &self,
        link: &SpotifyLink,
    ) -> CommandResult<Result<SpotifyEntity, SpotifyError>> {
        let response = self
            .http
            .get(link.embed_url())
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .send()
            .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(Err(SpotifyError::NotFound));
        }
        let html = response.error_for_status()?.text().await?;
        Ok(spotify::parse_embed(&html))
    }

    pub async fn search(
        &self,
        query: &str,
        kind: SpotifyKind,
    ) -> CommandResult<Option<SpotifyLink>> {
        let token = self.token().await?;
        let json = self
            .http
            .get(SEARCH_URL)
            .bearer_auth(token)
            .query(&[("q", query), ("type", kind.as_str()), ("limit", "5")])
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        Ok(spotify::parse_search(&json, kind)?)
    }

    async fn token(&self) -> CommandResult<String> {
        let (id, secret) = self
            .credentials
            .as_ref()
            .ok_or("Spotify credentials are not set")?;

        let mut cached = self.token.lock().await;
        if let Some((token, expires)) = cached.as_ref()
            && Instant::now() < *expires
        {
            return Ok(token.clone());
        }

        let json = self
            .http
            .post(TOKEN_URL)
            .basic_auth(id, Some(secret))
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let data: Value = serde_json::from_str(&json)?;
        let token = data["access_token"]
            .as_str()
            .ok_or("Spotify returned no access token")?
            .to_string();
        let lifetime = Duration::from_secs(data["expires_in"].as_u64().unwrap_or(3600));
        let expires = Instant::now() + lifetime.saturating_sub(TOKEN_MARGIN);

        *cached = Some((token.clone(), expires));
        Ok(token)
    }
}
