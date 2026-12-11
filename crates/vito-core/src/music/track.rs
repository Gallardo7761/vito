use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    title: String,
    url: String,
    thumbnail: Option<String>,
    author: String,
    duration: Option<Duration>,
    requested_by: String,
    audio: Option<String>,
}

impl Track {
    pub fn new(
        title: String,
        url: String,
        thumbnail: Option<String>,
        author: String,
        duration: Option<Duration>,
        requested_by: String,
    ) -> Self {
        Self {
            title,
            url,
            thumbnail,
            author,
            duration,
            requested_by,
            audio: None,
        }
    }

    pub fn with_audio(mut self, audio: String) -> Self {
        self.audio = Some(audio);
        self
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn thumbnail(&self) -> Option<&str> {
        self.thumbnail.as_deref()
    }

    pub fn author(&self) -> &str {
        &self.author
    }

    pub fn duration(&self) -> Option<Duration> {
        self.duration
    }

    pub fn requested_by(&self) -> &str {
        &self.requested_by
    }

    pub fn audio(&self) -> &str {
        self.audio.as_deref().unwrap_or(&self.url)
    }
}

pub fn format_duration(duration: Duration) -> String {
    let seconds = duration.as_secs() % 60;
    let minutes = duration.as_secs() / 60 % 60;
    let hours = duration.as_secs() / 3600;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}
pub fn parse_duration(input: &str) -> Option<Duration> {
    let parts: Vec<&str> = input.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }

    let mut seconds: u64 = 0;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let value: u64 = part.parse().ok()?;
        if i > 0 && value >= 60 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(value)?;
    }
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_positions() {
        assert_eq!(parse_duration("0"), Some(Duration::from_secs(0)));
        assert_eq!(parse_duration("90"), Some(Duration::from_secs(90)));
        assert_eq!(parse_duration(" 1:30 "), Some(Duration::from_secs(90)));
        assert_eq!(parse_duration("3:07"), Some(Duration::from_secs(187)));
        assert_eq!(parse_duration("1:02:45"), Some(Duration::from_secs(3765)));
        assert_eq!(parse_duration("0:00:05"), Some(Duration::from_secs(5)));
    }

    #[test]
    fn rejects_bad_positions() {
        for bad in [
            "", ":", "1:", ":30", "1:60", "1:2:3:4", "-5", "1.5", "abc", "1:30s", "+5",
        ] {
            assert_eq!(parse_duration(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn parse_is_the_inverse_of_format() {
        for secs in [0, 59, 60, 187, 3599, 3600, 3765, 86399] {
            let duration = Duration::from_secs(secs);
            assert_eq!(parse_duration(&format_duration(duration)), Some(duration));
        }
    }

    #[test]
    fn audio_defaults_to_url() {
        let track = Track::new(
            "t".to_string(),
            "https://open.spotify.com/track/x".to_string(),
            None,
            "a".to_string(),
            None,
            "u".to_string(),
        );
        assert_eq!(track.audio(), "https://open.spotify.com/track/x");
        let track = track.with_audio("ytsearch1:a - t".to_string());
        assert_eq!(track.audio(), "ytsearch1:a - t");
        assert_eq!(track.url(), "https://open.spotify.com/track/x");
    }

    #[test]
    fn test_formatting() {
        assert_eq!(format_duration(Duration::from_secs(0)), "0:00");
        assert_eq!(format_duration(Duration::from_secs(187)), "3:07");
        assert_eq!(format_duration(Duration::from_secs(3765)), "1:02:45");
    }
}
