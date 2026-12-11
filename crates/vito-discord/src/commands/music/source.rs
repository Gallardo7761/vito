use std::error::Error;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use songbird::input::{Compose, YoutubeDl};
use tokio::process::Command;
use vito_core::error::SpotifyError;
use vito_core::music::query::{self, Query};
use vito_core::music::spotify::{SpotifyKind, SpotifyLink};
use vito_core::music::track::Track;

use super::spotify::Spotify;

pub const MAX_TRACKS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    YouTube,
    Spotify(SpotifyKind),
}

impl Origin {
    pub const CHOICES: [(&str, &str); 4] = [
        ("YouTube", "youtube"),
        ("Spotify: canción", "spotify_track"),
        ("Spotify: álbum", "spotify_album"),
        ("Spotify: playlist", "spotify_playlist"),
    ];

    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("spotify_track") => Origin::Spotify(SpotifyKind::Track),
            Some("spotify_album") => Origin::Spotify(SpotifyKind::Album),
            Some("spotify_playlist") => Origin::Spotify(SpotifyKind::Playlist),
            _ => Origin::YouTube,
        }
    }
}

pub struct Loaded {
    pub tracks: Vec<Track>,
    pub collection: Option<(String, String)>,
    pub left_out: usize,
}

impl Loaded {
    fn one(track: Track) -> Self {
        Self {
            tracks: vec![track],
            collection: None,
            left_out: 0,
        }
    }

    fn many(mut tracks: Vec<Track>, name: String, url: String) -> Self {
        let left_out = tracks.len().saturating_sub(MAX_TRACKS);
        tracks.truncate(MAX_TRACKS);
        Self {
            tracks,
            collection: Some((name, url)),
            left_out,
        }
    }
}

pub struct LoadError {
    pub message: &'static str,
    pub cause: Option<Box<dyn Error + Send + Sync>>,
}

impl LoadError {
    fn user(message: &'static str) -> Self {
        Self {
            message,
            cause: None,
        }
    }

    fn failed(message: &'static str) -> impl FnOnce(Box<dyn Error + Send + Sync>) -> Self {
        move |cause| Self {
            message,
            cause: Some(cause),
        }
    }
}

pub async fn load(
    http: &reqwest::Client,
    spotify: &Spotify,
    input: &str,
    origin: Origin,
    requested_by: &str,
) -> Result<Loaded, LoadError> {
    match query::parse(input) {
        Query::Url(url) => youtube_video(YoutubeDl::new(http.clone(), url), requested_by)
            .await
            .map(Loaded::one)
            .map_err(LoadError::failed("No he podido cargar esa canción")),
        Query::Playlist(url) => youtube_playlist(&url, requested_by)
            .await
            .map_err(LoadError::failed("No he podido cargar esa playlist"))?
            .ok_or_else(|| LoadError::user("Esa playlist está vacía o es privada")),
        Query::Spotify(link) => spotify_link(spotify, &link, requested_by).await,
        Query::Unsupported(_) => Err(LoadError::user(
            "De ese enlace solo puedo poner canciones, álbumes y playlists",
        )),
        Query::Search(search) => match origin {
            Origin::YouTube => {
                youtube_video(YoutubeDl::new_search(http.clone(), search), requested_by)
                    .await
                    .map(Loaded::one)
                    .map_err(LoadError::failed("No he encontrado nada con eso"))
            }
            Origin::Spotify(kind) => {
                if !spotify.can_search() {
                    return Err(LoadError::user(
                        "No tengo configurada la búsqueda en Spotify: pásame un enlace",
                    ));
                }
                let link = spotify
                    .search(&search, kind)
                    .await
                    .map_err(LoadError::failed("No he podido buscar en Spotify"))?
                    .ok_or_else(|| LoadError::user("No he encontrado nada con eso en Spotify"))?;
                spotify_link(spotify, &link, requested_by).await
            }
        },
    }
}

async fn spotify_link(
    spotify: &Spotify,
    link: &SpotifyLink,
    requested_by: &str,
) -> Result<Loaded, LoadError> {
    let entity = spotify
        .entity(link)
        .await
        .map_err(LoadError::failed("No he podido leer eso de Spotify"))?
        .map_err(|e| match e {
            SpotifyError::NotFound => LoadError::user("No he encontrado eso en Spotify"),
            SpotifyError::Empty => LoadError::user("No tiene canciones que pueda poner"),
            SpotifyError::UnexpectedPage => {
                LoadError::failed("No he podido leer eso de Spotify")(e.into())
            }
        })?;

    if link.kind() == SpotifyKind::Track {
        let track = entity.into_tracks(requested_by).into_iter().next();
        return track
            .map(Loaded::one)
            .ok_or_else(|| LoadError::user("No he encontrado eso en Spotify"));
    }
    let name = entity.name.clone();
    Ok(Loaded::many(
        entity.into_tracks(requested_by),
        name,
        link.url(),
    ))
}

async fn youtube_video(
    mut source: YoutubeDl<'static>,
    requested_by: &str,
) -> Result<Track, Box<dyn Error + Send + Sync>> {
    let metadata = source.aux_metadata().await?;

    let url = metadata.source_url.ok_or("yt-dlp returned no URL")?;
    let author = metadata
        .artist
        .or(metadata.channel)
        .unwrap_or_else(|| "Desconocido".to_string());

    Ok(Track::new(
        metadata.title.unwrap_or_else(|| "Sin título".to_string()),
        url,
        metadata.thumbnail,
        author,
        metadata.duration,
        requested_by.to_string(),
    ))
}

/// Lists the videos of a playlist without opening each one
/// (`--flat-playlist`), which takes a second instead of minutes.
async fn youtube_playlist(
    url: &str,
    requested_by: &str,
) -> Result<Option<Loaded>, Box<dyn Error + Send + Sync>> {
    // One more than the limit, to know whether something was left out.
    let end = (MAX_TRACKS + 1).to_string();
    let output = Command::new("yt-dlp")
        .args([
            "-q",
            "--no-warnings",
            "--flat-playlist",
            "-J",
            "--playlist-end",
            &end,
            "--",
            url,
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        return Err(format!("yt-dlp exited with {}", output.status).into());
    }

    let data: Value = serde_json::from_slice(&output.stdout)?;
    let owner = text(&data["channel"]).or_else(|| text(&data["uploader"]));
    let tracks: Vec<Track> = data["entries"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| playlist_entry(entry, owner.as_deref(), requested_by))
                .collect()
        })
        .unwrap_or_default();

    if tracks.is_empty() {
        return Ok(None);
    }
    let name = text(&data["title"]).unwrap_or_else(|| "Playlist".to_string());
    Ok(Some(Loaded::many(tracks, name, url.to_string())))
}

fn playlist_entry(entry: &Value, owner: Option<&str>, requested_by: &str) -> Option<Track> {
    let id = entry["id"].as_str().filter(|id| {
        id.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })?;
    let title = text(&entry["title"])?;
    if title == "[Private video]" || title == "[Deleted video]" {
        return None;
    }
    let author = text(&entry["channel"])
        .or_else(|| text(&entry["uploader"]))
        .or_else(|| owner.map(str::to_string))
        .unwrap_or_else(|| "Desconocido".to_string());
    let duration = entry["duration"]
        .as_f64()
        .filter(|secs| *secs > 0.0)
        .map(Duration::from_secs_f64);

    Some(Track::new(
        title,
        format!("https://www.youtube.com/watch?v={id}"),
        Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")),
        author,
        duration,
        requested_by.to_string(),
    ))
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
