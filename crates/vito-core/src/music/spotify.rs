use std::time::Duration;

use serde_json::Value;

use crate::error::SpotifyError;
use crate::music::track::Track;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotifyKind {
    Track,
    Album,
    Playlist,
}

impl SpotifyKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SpotifyKind::Track => "track",
            SpotifyKind::Album => "album",
            SpotifyKind::Playlist => "playlist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyLink {
    kind: SpotifyKind,
    id: String,
}

impl SpotifyLink {
    pub fn new(kind: SpotifyKind, id: &str) -> Option<Self> {
        let valid =
            !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric());
        valid.then(|| Self {
            kind,
            id: id.to_string(),
        })
    }

    pub fn kind(&self) -> SpotifyKind {
        self.kind
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn url(&self) -> String {
        format!(
            "https://open.spotify.com/{}/{}",
            self.kind.as_str(),
            self.id
        )
    }

    pub fn embed_url(&self) -> String {
        format!(
            "https://open.spotify.com/embed/{}/{}",
            self.kind.as_str(),
            self.id
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifySong {
    pub id: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub duration: Option<Duration>,
}

impl SpotifySong {
    pub fn artists(&self) -> String {
        if self.artists.is_empty() {
            "Desconocido".to_string()
        } else {
            self.artists.join(", ")
        }
    }

    pub fn youtube_search(&self) -> String {
        match self.artists.first() {
            Some(artist) => format!("ytsearch1:{artist} - {} audio", self.title),
            None => format!("ytsearch1:{} audio", self.title),
        }
    }

    pub fn into_track(self, image: Option<&str>, requested_by: &str) -> Track {
        let url = match &self.id {
            Some(id) => format!("https://open.spotify.com/track/{id}"),
            None => format!(
                "https://open.spotify.com/search/{}",
                self.title.replace(' ', "%20")
            ),
        };
        let audio = self.youtube_search();
        let author = self.artists();
        Track::new(
            self.title,
            url,
            image.map(str::to_string),
            author,
            self.duration,
            requested_by.to_string(),
        )
        .with_audio(audio)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyEntity {
    pub kind: SpotifyKind,
    pub name: String,
    pub image: Option<String>,
    pub songs: Vec<SpotifySong>,
}

impl SpotifyEntity {
    pub fn into_tracks(self, requested_by: &str) -> Vec<Track> {
        let image = self.image;
        self.songs
            .into_iter()
            .map(|song| song.into_track(image.as_deref(), requested_by))
            .collect()
    }
}

pub fn parse_embed(html: &str) -> Result<SpotifyEntity, SpotifyError> {
    const START: &str = r#"<script id="__NEXT_DATA__" type="application/json">"#;
    let json = html
        .split_once(START)
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(json, _)| json)
        .ok_or(SpotifyError::UnexpectedPage)?;
    let data: Value = serde_json::from_str(json).map_err(|_| SpotifyError::UnexpectedPage)?;

    let entity = data
        .pointer("/props/pageProps/state/data/entity")
        .filter(|entity| entity.is_object())
        .ok_or(SpotifyError::NotFound)?;
    parse_entity(entity)
}

fn parse_entity(entity: &Value) -> Result<SpotifyEntity, SpotifyError> {
    let kind = match entity["type"].as_str() {
        Some("track") => SpotifyKind::Track,
        Some("album") => SpotifyKind::Album,
        Some("playlist") => SpotifyKind::Playlist,
        _ => return Err(SpotifyError::UnexpectedPage),
    };
    let name = text(&entity["name"])
        .or_else(|| text(&entity["title"]))
        .ok_or(SpotifyError::UnexpectedPage)?;
    let image = largest_image(entity);

    let songs = if kind == SpotifyKind::Track {
        let artists = entity["artists"]
            .as_array()
            .map(|artists| artists.iter().filter_map(|a| text(&a["name"])).collect())
            .unwrap_or_default();
        vec![SpotifySong {
            id: text(&entity["id"]),
            title: name.clone(),
            artists,
            duration: millis(&entity["duration"]),
        }]
    } else {
        entity["trackList"]
            .as_array()
            .map(|list| list.iter().filter_map(parse_list_item).collect())
            .unwrap_or_default()
    };

    if songs.is_empty() {
        return Err(SpotifyError::Empty);
    }
    Ok(SpotifyEntity {
        kind,
        name,
        image,
        songs,
    })
}

fn parse_list_item(item: &Value) -> Option<SpotifySong> {
    let title = text(&item["title"])?;
    let id = item["uri"]
        .as_str()
        .and_then(|uri| uri.strip_prefix("spotify:track:"))
        .filter(|id| SpotifyLink::new(SpotifyKind::Track, id).is_some())
        .map(str::to_string);
    // The embed joins the artists with a comma and a no-break space.
    let artists = item["subtitle"]
        .as_str()
        .map(|subtitle| {
            subtitle
                .split(',')
                .map(|artist| artist.replace('\u{a0}', " ").trim().to_string())
                .filter(|artist| !artist.is_empty())
                .collect()
        })
        .unwrap_or_default();
    Some(SpotifySong {
        id,
        title,
        artists,
        duration: millis(&item["duration"]),
    })
}

fn largest_image(entity: &Value) -> Option<String> {
    let candidates = [
        &entity["visualIdentity"]["image"],
        &entity["coverArt"]["sources"],
    ];
    candidates
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|image| {
            let url = image["url"].as_str()?;
            let size = image["maxWidth"]
                .as_u64()
                .or_else(|| image["width"].as_u64())
                .unwrap_or(0);
            Some((size, url))
        })
        .max_by_key(|(size, _)| *size)
        .map(|(_, url)| url.to_string())
}

fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn millis(value: &Value) -> Option<Duration> {
    value
        .as_u64()
        .filter(|ms| *ms > 0)
        .map(Duration::from_millis)
}

pub fn parse_search(json: &str, kind: SpotifyKind) -> Result<Option<SpotifyLink>, SpotifyError> {
    let data: Value = serde_json::from_str(json).map_err(|_| SpotifyError::UnexpectedPage)?;
    let key = format!("{}s", kind.as_str());
    let items = data[&key]["items"]
        .as_array()
        .ok_or(SpotifyError::UnexpectedPage)?;
    Ok(items
        .iter()
        .filter_map(|item| item["id"].as_str())
        .find_map(|id| SpotifyLink::new(kind, id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(entity: &str) -> String {
        format!(
            r#"<html><head></head><body><script id="__NEXT_DATA__" type="application/json">{{"props":{{"pageProps":{{"state":{{"data":{{"entity":{entity}}}}}}}}}}}</script></body></html>"#
        )
    }

    const TRACK: &str = r#"{
        "type": "track",
        "id": "4uLU6hMCjMI75M1A2tKUQC",
        "name": "Never Gonna Give You Up",
        "artists": [{"name": "Rick Astley", "uri": "spotify:artist:x"}],
        "duration": 213560,
        "visualIdentity": {"image": [
            {"url": "https://img/300", "maxWidth": 300},
            {"url": "https://img/640", "maxWidth": 640},
            {"url": "https://img/64", "maxWidth": 64}
        ]}
    }"#;

    const PLAYLIST: &str = r#"{
        "type": "playlist",
        "name": "Mix",
        "coverArt": {"sources": [{"url": "https://cover", "width": null}]},
        "trackList": [
            {"uri": "spotify:track:0KZi2EIPlUGzm75Mcp9MGo", "title": "VOGUE", "subtitle": "Don Toliver, Tame Impala", "duration": 187906},
            {"uri": "spotify:local:abc", "title": "Local", "subtitle": "", "duration": 0},
            {"uri": "spotify:track:x", "subtitle": "No title"}
        ]
    }"#;

    #[test]
    fn link_urls() {
        let link = SpotifyLink::new(SpotifyKind::Album, "abc123").unwrap();
        assert_eq!(link.url(), "https://open.spotify.com/album/abc123");
        assert_eq!(
            link.embed_url(),
            "https://open.spotify.com/embed/album/abc123"
        );
    }

    #[test]
    fn link_ids_must_be_base62() {
        for bad in ["", "a/b", "a?b", "a b", "ñ"] {
            assert!(
                SpotifyLink::new(SpotifyKind::Track, bad).is_none(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn parses_a_track() {
        let entity = parse_embed(&page(TRACK)).unwrap();
        assert_eq!(entity.kind, SpotifyKind::Track);
        assert_eq!(entity.name, "Never Gonna Give You Up");
        assert_eq!(entity.image.as_deref(), Some("https://img/640"));
        assert_eq!(
            entity.songs,
            [SpotifySong {
                id: Some("4uLU6hMCjMI75M1A2tKUQC".to_string()),
                title: "Never Gonna Give You Up".to_string(),
                artists: vec!["Rick Astley".to_string()],
                duration: Some(Duration::from_millis(213560)),
            }]
        );
    }

    #[test]
    fn parses_a_playlist() {
        let entity = parse_embed(&page(PLAYLIST)).unwrap();
        assert_eq!(entity.kind, SpotifyKind::Playlist);
        assert_eq!(entity.image.as_deref(), Some("https://cover"));
        assert_eq!(entity.songs.len(), 2);

        let vogue = &entity.songs[0];
        assert_eq!(vogue.artists, ["Don Toliver", "Tame Impala"]);
        assert_eq!(vogue.id.as_deref(), Some("0KZi2EIPlUGzm75Mcp9MGo"));

        let local = &entity.songs[1];
        assert_eq!(local.id, None);
        assert!(local.artists.is_empty());
        assert_eq!(local.duration, None);
    }

    #[test]
    fn songs_become_tracks_that_search_youtube() {
        let tracks = parse_embed(&page(PLAYLIST)).unwrap().into_tracks("user");
        let vogue = &tracks[0];
        assert_eq!(
            vogue.url(),
            "https://open.spotify.com/track/0KZi2EIPlUGzm75Mcp9MGo"
        );
        assert_eq!(vogue.audio(), "ytsearch1:Don Toliver - VOGUE audio");
        assert_eq!(vogue.author(), "Don Toliver, Tame Impala");
        assert_eq!(vogue.thumbnail(), Some("https://cover"));
        assert_eq!(vogue.requested_by(), "user");

        let local = &tracks[1];
        assert_eq!(local.audio(), "ytsearch1:Local audio");
        assert_eq!(local.author(), "Desconocido");
    }

    #[test]
    fn missing_entity_is_not_found() {
        assert_eq!(parse_embed(&page("null")), Err(SpotifyError::NotFound));
    }

    #[test]
    fn empty_playlist_is_empty() {
        let empty = r#"{"type": "playlist", "name": "x", "trackList": []}"#;
        assert_eq!(parse_embed(&page(empty)), Err(SpotifyError::Empty));
    }

    #[test]
    fn other_pages_are_unexpected() {
        for html in [
            "",
            "<html></html>",
            r#"<script id="__NEXT_DATA__" type="application/json">{</script>"#,
        ] {
            assert_eq!(parse_embed(html), Err(SpotifyError::UnexpectedPage));
        }
    }

    #[test]
    fn search_returns_the_first_valid_result() {
        let json =
            r#"{"playlists": {"items": [null, {"id": "bad id"}, {"id": "abc"}, {"id": "def"}]}}"#;
        let link = parse_search(json, SpotifyKind::Playlist).unwrap().unwrap();
        assert_eq!(link.id(), "abc");
        assert_eq!(link.kind(), SpotifyKind::Playlist);
    }

    #[test]
    fn search_without_results() {
        let json = r#"{"tracks": {"items": []}}"#;
        assert_eq!(parse_search(json, SpotifyKind::Track), Ok(None));
        assert_eq!(
            parse_search(json, SpotifyKind::Album),
            Err(SpotifyError::UnexpectedPage)
        );
    }
}
