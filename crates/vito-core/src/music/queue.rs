use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;

use rand::Rng;
use rand::seq::SliceRandom;

use crate::music::track::Track;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    Off,
    Track,
    Queue,
}

impl LoopMode {
    pub const ALL: [LoopMode; 3] = [LoopMode::Off, LoopMode::Track, LoopMode::Queue];

    pub fn as_str(self) -> &'static str {
        match self {
            LoopMode::Off => "off",
            LoopMode::Track => "track",
            LoopMode::Queue => "queue",
        }
    }
}

impl fmt::Display for LoopMode {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for LoopMode {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        LoopMode::ALL
            .into_iter()
            .find(|mode| mode.as_str().eq_ignore_ascii_case(s.trim()))
            .ok_or(())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct QueuePage<'a> {
    pub page: usize,
    pub pages: usize,
    pub tracks: Vec<(usize, &'a Track)>,
}

#[derive(Debug, Default)]
pub struct Queue {
    current_track: Option<Track>,
    next_tracks: VecDeque<Track>,
    loop_mode: LoopMode,
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, track: Track) -> usize {
        if self.current_track.is_none() {
            self.current_track = Some(track);
            return 0;
        }

        self.next_tracks.push_back(track);
        self.next_tracks.len()
    }

    pub fn push_many(&mut self, tracks: impl IntoIterator<Item = Track>) -> Option<usize> {
        let mut tracks = tracks.into_iter();
        let first = self.push(tracks.next()?);
        self.next_tracks.extend(tracks);
        Some(first)
    }

    pub fn insert(&mut self, track: Track) -> usize {
        if self.current_track.is_none() {
            self.current_track = Some(track);
            return 0;
        }

        self.next_tracks.push_front(track);
        1
    }

    pub fn insert_many(&mut self, tracks: impl IntoIterator<Item = Track>) -> Option<usize> {
        let mut tracks = tracks.into_iter();
        let first = self.insert(tracks.next()?);
        let rest: Vec<Track> = tracks.collect();
        let at = usize::from(first == 1);
        for (i, track) in rest.into_iter().enumerate() {
            self.next_tracks.insert(at + i, track);
        }
        Some(first)
    }

    pub fn advance(&mut self) -> Option<&Track> {
        if self.loop_mode == LoopMode::Track {
            return self.current();
        }
        self.skip()
    }

    pub fn skip(&mut self) -> Option<&Track> {
        let ended = self.current_track.take();
        if self.loop_mode == LoopMode::Queue
            && let Some(track) = ended
        {
            self.next_tracks.push_back(track);
        }
        self.current_track = self.next_tracks.pop_front();
        self.current()
    }

    pub fn discard(&mut self) -> Option<&Track> {
        self.current_track = self.next_tracks.pop_front();
        self.current()
    }

    pub fn shuffle(&mut self, rng: &mut impl Rng) {
        self.next_tracks.make_contiguous().shuffle(rng);
    }

    pub fn clear(&mut self) {
        self.current_track = None;
        self.next_tracks.clear();
    }

    pub fn current(&self) -> Option<&Track> {
        self.current_track.as_ref()
    }

    pub fn upcoming(&self) -> impl Iterator<Item = &Track> {
        self.next_tracks.iter()
    }

    pub fn upcoming_len(&self) -> usize {
        self.next_tracks.len()
    }

    /// The tracks waiting on `page` (from 0), `size` per page.
    pub fn upcoming_page(&self, page: usize, size: usize) -> QueuePage<'_> {
        let size = size.max(1);
        let pages = self.next_tracks.len().div_ceil(size).max(1);
        let page = page.min(pages - 1);
        let tracks = self
            .next_tracks
            .iter()
            .enumerate()
            .skip(page * size)
            .take(size)
            .map(|(i, track)| (i + 1, track))
            .collect();
        QueuePage {
            page,
            pages,
            tracks,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.current_track.is_none() && self.next_tracks.is_empty()
    }

    pub fn loop_mode(&self) -> LoopMode {
        self.loop_mode
    }

    pub fn set_loop(&mut self, mode: LoopMode) {
        self.loop_mode = mode;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str) -> Track {
        Track::new(
            title.to_string(),
            format!("https://youtu.be/{title}"),
            None,
            "author".to_string(),
            None,
            "user".to_string(),
        )
    }

    fn titles(queue: &Queue) -> Vec<&str> {
        queue.upcoming().map(Track::title).collect()
    }

    fn current(queue: &Queue) -> Option<&str> {
        queue.current().map(Track::title)
    }

    fn queue_of(names: &[&str]) -> Queue {
        let mut queue = Queue::new();
        for name in names {
            queue.push(track(name));
        }
        queue
    }

    #[test]
    fn new_queue_is_empty() {
        let queue = Queue::new();
        assert!(queue.is_empty());
        assert!(queue.current().is_none());
        assert_eq!(queue.upcoming().count(), 0);
    }

    #[test]
    fn first_push_plays_now() {
        let mut queue = Queue::new();
        assert_eq!(queue.push(track("a")), 0);
        assert_eq!(queue.current().map(Track::title), Some("a"));
        assert!(!queue.is_empty());
    }

    #[test]
    fn next_pushes_wait_in_order() {
        let mut queue = Queue::new();
        queue.push(track("a"));
        assert_eq!(queue.push(track("b")), 1);
        assert_eq!(queue.push(track("c")), 2);
        assert_eq!(queue.current().map(Track::title), Some("a"));
        assert_eq!(titles(&queue), ["b", "c"]);
    }

    #[test]
    fn advance_plays_next_until_empty() {
        let mut queue = Queue::new();
        queue.push(track("a"));
        queue.push(track("b"));

        assert_eq!(queue.advance().map(Track::title), Some("b"));
        assert_eq!(titles(&queue), Vec::<&str>::new());
        assert!(queue.advance().is_none());
        assert!(queue.is_empty());
    }

    #[test]
    fn advance_on_empty_queue_does_nothing() {
        let mut queue = Queue::new();
        assert!(queue.advance().is_none());
        assert!(queue.is_empty());
    }

    #[test]
    fn push_after_finishing_plays_now() {
        let mut queue = Queue::new();
        queue.push(track("a"));
        queue.advance();
        assert_eq!(queue.push(track("b")), 0);
        assert_eq!(queue.current().map(Track::title), Some("b"));
    }

    #[test]
    fn clear_removes_everything() {
        let mut queue = Queue::new();
        queue.push(track("a"));
        queue.push(track("b"));
        queue.clear();
        assert!(queue.is_empty());
        assert!(queue.current().is_none());
    }

    #[test]
    fn loop_mode_parses_its_names() {
        for mode in LoopMode::ALL {
            assert_eq!(mode.as_str().parse(), Ok(mode));
        }
        assert_eq!(" Track ".parse(), Ok(LoopMode::Track));
        assert_eq!("song".parse::<LoopMode>(), Err(()));
        assert_eq!(Queue::new().loop_mode(), LoopMode::Off);
    }

    #[test]
    fn loop_track_repeats_the_same_track() {
        let mut queue = queue_of(&["a", "b"]);
        queue.set_loop(LoopMode::Track);
        assert_eq!(queue.advance().map(Track::title), Some("a"));
        assert_eq!(queue.advance().map(Track::title), Some("a"));
        assert_eq!(titles(&queue), ["b"]);
    }

    #[test]
    fn loop_queue_sends_the_ended_track_to_the_back() {
        let mut queue = queue_of(&["a", "b", "c"]);
        queue.set_loop(LoopMode::Queue);
        assert_eq!(queue.advance().map(Track::title), Some("b"));
        assert_eq!(titles(&queue), ["c", "a"]);
    }

    #[test]
    fn loop_queue_with_one_track_repeats_it() {
        let mut queue = queue_of(&["a"]);
        queue.set_loop(LoopMode::Queue);
        assert_eq!(queue.advance().map(Track::title), Some("a"));
        assert_eq!(titles(&queue), Vec::<&str>::new());
    }

    #[test]
    fn loop_modes_on_empty_queue_do_nothing() {
        for mode in LoopMode::ALL {
            let mut queue = Queue::new();
            queue.set_loop(mode);
            assert!(queue.advance().is_none());
            assert!(queue.skip().is_none());
            assert!(queue.is_empty());
        }
    }

    #[test]
    fn skip_leaves_a_looped_track() {
        let mut queue = queue_of(&["a", "b"]);
        queue.set_loop(LoopMode::Track);
        assert_eq!(queue.skip().map(Track::title), Some("b"));
        assert!(queue.skip().is_none());
    }

    #[test]
    fn skip_in_loop_queue_keeps_the_track() {
        let mut queue = queue_of(&["a", "b"]);
        queue.set_loop(LoopMode::Queue);
        assert_eq!(queue.skip().map(Track::title), Some("b"));
        assert_eq!(titles(&queue), ["a"]);
    }

    #[test]
    fn discard_drops_the_track_in_every_mode() {
        for mode in LoopMode::ALL {
            let mut queue = queue_of(&["a", "b"]);
            queue.set_loop(mode);
            assert_eq!(queue.discard().map(Track::title), Some("b"));
            assert!(queue.upcoming().next().is_none());
        }
    }

    #[test]
    fn push_many_keeps_order_and_returns_first_position() {
        let mut queue = Queue::new();
        assert_eq!(queue.push_many([track("a"), track("b")]), Some(0));
        assert_eq!(queue.push_many([track("c"), track("d")]), Some(2));
        assert_eq!(current(&queue), Some("a"));
        assert_eq!(titles(&queue), ["b", "c", "d"]);
        assert_eq!(queue.push_many([]), None);
        assert_eq!(queue.upcoming_len(), 3);
    }

    #[test]
    fn insert_many_goes_right_after_the_current_track() {
        let mut queue = queue_of(&["a", "z"]);
        assert_eq!(queue.insert_many([track("b"), track("c")]), Some(1));
        assert_eq!(titles(&queue), ["b", "c", "z"]);

        let mut empty = Queue::new();
        assert_eq!(empty.insert_many([track("a"), track("b")]), Some(0));
        assert_eq!(current(&empty), Some("a"));
        assert_eq!(titles(&empty), ["b"]);
    }

    #[test]
    fn shuffle_keeps_current_and_the_same_tracks() {
        use rand::SeedableRng;
        use rand::rngs::StdRng;

        let names: Vec<String> = (0..20).map(|i| i.to_string()).collect();
        let mut queue = Queue::new();
        queue.push(track("now"));
        queue.push_many(names.iter().map(|n| track(n)));

        queue.shuffle(&mut StdRng::seed_from_u64(42));

        assert_eq!(current(&queue), Some("now"));
        let shuffled = titles(&queue);
        assert_ne!(shuffled, names);
        let mut sorted = shuffled.clone();
        sorted.sort_unstable();
        let mut expected: Vec<&str> = names.iter().map(String::as_str).collect();
        expected.sort_unstable();
        assert_eq!(sorted, expected);
    }

    fn page_titles<'a>(page: &QueuePage<'a>) -> Vec<(usize, &'a str)> {
        page.tracks.iter().map(|(i, t)| (*i, t.title())).collect()
    }

    #[test]
    fn pages_split_the_upcoming_tracks() {
        let queue = queue_of(&["now", "a", "b", "c", "d", "e"]);
        let first = queue.upcoming_page(0, 2);
        assert_eq!((first.page, first.pages), (0, 3));
        assert_eq!(page_titles(&first), [(1, "a"), (2, "b")]);

        let last = queue.upcoming_page(2, 2);
        assert_eq!(page_titles(&last), [(5, "e")]);
    }

    #[test]
    fn page_past_the_end_shows_the_last_one() {
        let queue = queue_of(&["now", "a", "b", "c"]);
        let page = queue.upcoming_page(99, 2);
        assert_eq!((page.page, page.pages), (1, 2));
        assert_eq!(page_titles(&page), [(3, "c")]);
    }

    #[test]
    fn empty_queue_has_one_empty_page() {
        for queue in [Queue::new(), queue_of(&["now"])] {
            let page = queue.upcoming_page(3, 10);
            assert_eq!((page.page, page.pages), (0, 1));
            assert!(page.tracks.is_empty());
        }
    }

    #[test]
    fn exact_pages_and_zero_size() {
        let queue = queue_of(&["now", "a", "b", "c", "d"]);
        assert_eq!(queue.upcoming_page(0, 2).pages, 2);
        let page = queue.upcoming_page(1, 0);
        assert_eq!((page.page, page.pages), (1, 4));
        assert_eq!(page_titles(&page), [(2, "b")]);
    }
}
