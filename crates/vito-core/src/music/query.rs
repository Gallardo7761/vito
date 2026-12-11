use crate::music::spotify::{SpotifyKind, SpotifyLink};

const YOUTUBE_HOSTS: [&str; 4] = [
    "youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
];

const SPOTIFY_HOSTS: [&str; 2] = ["open.spotify.com", "play.spotify.com"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    Url(String),
    Playlist(String),
    Spotify(SpotifyLink),
    Unsupported(String),
    Search(String),
}

pub fn parse(input: &str) -> Query {
    let input = input.trim();

    if let Some(uri) = input.strip_prefix("spotify:") {
        return spotify_uri(uri)
            .map_or_else(|| Query::Unsupported(input.to_string()), Query::Spotify);
    }

    let Some(rest) = input
        .strip_prefix("https://")
        .or_else(|| input.strip_prefix("http://"))
    else {
        return Query::Search(input.to_string());
    };

    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.strip_prefix("www.").unwrap_or(host);
    let (path, params) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or_default();

    if YOUTUBE_HOSTS.contains(&host) {
        if is_youtube_playlist(host, path, params) {
            Query::Playlist(input.to_string())
        } else {
            Query::Url(input.to_string())
        }
    } else if SPOTIFY_HOSTS.contains(&host) {
        spotify_path(path).map_or_else(|| Query::Unsupported(input.to_string()), Query::Spotify)
    } else {
        Query::Search(input.to_string())
    }
}

fn is_youtube_playlist(host: &str, path: &str, params: &str) -> bool {
    if host == "youtu.be" {
        return false;
    }
    let has = |key: &str| {
        params.split('&').any(|param| {
            param
                .split_once('=')
                .is_some_and(|(k, v)| k == key && !v.is_empty())
        })
    };
    let path = path.trim_end_matches('/');
    has("list") && (path == "playlist" || !has("v"))
}

fn spotify_path(path: &str) -> Option<SpotifyLink> {
    let mut segments = path.split('/').filter(|s| !s.is_empty()).peekable();
    while segments
        .next_if(|s| s.starts_with("intl-") || *s == "embed")
        .is_some()
    {}
    let kind = segments.next()?;
    let id = segments.next()?;
    spotify_link(kind, id)
}

fn spotify_uri(uri: &str) -> Option<SpotifyLink> {
    let (kind, id) = uri.split_once(':')?;
    spotify_link(kind, id)
}

fn spotify_link(kind: &str, id: &str) -> Option<SpotifyLink> {
    let kind = match kind {
        "track" => SpotifyKind::Track,
        "album" => SpotifyKind::Album,
        "playlist" => SpotifyKind::Playlist,
        _ => return None,
    };
    SpotifyLink::new(kind, id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Query {
        Query::Url(s.to_string())
    }

    fn playlist(s: &str) -> Query {
        Query::Playlist(s.to_string())
    }

    fn search(s: &str) -> Query {
        Query::Search(s.to_string())
    }

    fn spotify(kind: SpotifyKind, id: &str) -> Query {
        Query::Spotify(SpotifyLink::new(kind, id).unwrap())
    }

    #[test]
    fn youtube_links_are_urls() {
        for link in [
            "https://www.youtube.com/watch?v=abc",
            "https://youtube.com/watch?v=abc",
            "https://m.youtube.com/watch?v=abc",
            "https://music.youtube.com/watch?v=abc",
            "https://youtu.be/abc",
            "https://youtu.be/abc?list=PL1",
        ] {
            assert_eq!(parse(link), url(link));
        }
    }

    #[test]
    fn youtube_playlists_are_playlists() {
        for link in [
            "https://www.youtube.com/playlist?list=PL1",
            "https://music.youtube.com/playlist?list=PL1",
            "https://www.youtube.com/watch?list=PL1",
            "https://www.youtube.com/playlist?list=PL1&v=abc",
        ] {
            assert_eq!(parse(link), playlist(link));
        }
    }

    #[test]
    fn video_inside_a_playlist_is_a_url() {
        let link = "https://www.youtube.com/watch?v=abc&list=PL1&index=3";
        assert_eq!(parse(link), url(link));
    }

    #[test]
    fn empty_list_is_not_a_playlist() {
        let link = "https://www.youtube.com/watch?v=abc&list=";
        assert_eq!(parse(link), url(link));
    }

    #[test]
    fn http_is_accepted() {
        let link = "http://youtube.com/watch?v=abc";
        assert_eq!(parse(link), url(link));
    }

    #[test]
    fn host_without_path_is_url() {
        assert_eq!(parse("https://youtu.be"), url("https://youtu.be"));
    }

    #[test]
    fn text_is_search() {
        assert_eq!(parse("bad bunny"), search("bad bunny"));
    }

    #[test]
    fn domain_without_scheme_is_search() {
        assert_eq!(
            parse("youtube.com tutorial"),
            search("youtube.com tutorial")
        );
    }

    #[test]
    fn other_links_are_search() {
        let link = "https://example.com/video";
        assert_eq!(parse(link), search(link));
    }

    #[test]
    fn lookalike_hosts_are_search() {
        for link in [
            "https://notyoutube.com/watch?v=abc",
            "https://youtube.com.evil.com/watch?v=abc",
            "https://open.spotify.com.evil.com/track/abc",
        ] {
            assert_eq!(parse(link), search(link));
        }
    }

    #[test]
    fn input_is_trimmed() {
        assert_eq!(parse("   bad bunny   "), search("bad bunny"));
        assert_eq!(
            parse("  https://youtu.be/abc "),
            url("https://youtu.be/abc")
        );
    }

    #[test]
    fn spotify_links() {
        let id = "4uLU6hMCjMI75M1A2tKUQC";
        for (link, kind) in [
            (
                format!("https://open.spotify.com/track/{id}"),
                SpotifyKind::Track,
            ),
            (
                format!("https://open.spotify.com/track/{id}?si=xyz"),
                SpotifyKind::Track,
            ),
            (
                format!("https://open.spotify.com/intl-es/track/{id}"),
                SpotifyKind::Track,
            ),
            (
                format!("https://open.spotify.com/embed/album/{id}"),
                SpotifyKind::Album,
            ),
            (
                format!("https://open.spotify.com/playlist/{id}/"),
                SpotifyKind::Playlist,
            ),
            (
                format!("https://play.spotify.com/playlist/{id}#x"),
                SpotifyKind::Playlist,
            ),
            (format!("spotify:album:{id}"), SpotifyKind::Album),
        ] {
            assert_eq!(parse(&link), spotify(kind, id), "{link}");
        }
    }

    #[test]
    fn unsupported_spotify_links() {
        for link in [
            "https://open.spotify.com/artist/0gxyHStUsqpMadRV0Di1Qt",
            "https://open.spotify.com/episode/abc",
            "https://open.spotify.com/track/",
            "https://open.spotify.com/track/not-an-id!",
            "https://open.spotify.com",
            "spotify:show:abc",
            "spotify:track",
        ] {
            assert_eq!(parse(link), Query::Unsupported(link.to_string()), "{link}");
        }
    }
}
