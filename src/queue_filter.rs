//! Queue filters: exclusion rules parsed from the `QueueFilter` config list.

use crate::subsonic::models::{Child, MAX_RATING};

/// One exclusion rule; a song matching any rule stays out of bulk queue adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// `rating = N`: rated exactly N stars.
    RatingIs(u8),
    /// `rating <= N`: rated N stars or fewer.
    RatingAtMost(u8),
    /// `artist = NAME`: artist equals NAME, ignoring case.
    Artist(String),
    /// `genre = NAME`: genre equals NAME, ignoring case.
    Genre(String),
    /// `year = A` or `year = A-B`: release year within the inclusive range.
    Year(i32, i32),
    /// `duration < SECS`: shorter than SECS seconds.
    ShorterThan(i32),
    /// `duration > SECS`: longer than SECS seconds.
    LongerThan(i32),
}

impl Rule {
    /// Parse one rule line such as `rating <= 1` or `genre = Podcast`.
    ///
    /// ```
    /// use ferrosonic::queue_filter::Rule;
    /// assert_eq!(Rule::parse("rating <= 1"), Ok(Rule::RatingAtMost(1)));
    /// assert!(Rule::parse("rating > 1").is_err());
    /// ```
    ///
    /// # Errors
    /// Returns a message naming what is wrong with the line.
    pub fn parse(line: &str) -> Result<Self, String> {
        let line = line.trim();
        let field_end = line
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(line.len());
        let (field, rest) = line.split_at(field_end);
        let rest = rest.trim_start();
        let (op, value) = ["<=", "<", ">", "="]
            .iter()
            .find_map(|op| rest.strip_prefix(op).map(|v| (*op, v.trim())))
            .ok_or_else(|| "expected an operator (=, <=, <, >) after the field".to_string())?;
        if value.is_empty() {
            return Err("missing value".to_string());
        }
        match (field.to_ascii_lowercase().as_str(), op) {
            ("rating", "=") => parse_stars(value).map(Self::RatingIs),
            ("rating", "<=") => parse_stars(value).map(Self::RatingAtMost),
            ("artist", "=") => Ok(Self::Artist(value.to_lowercase())),
            ("genre", "=") => Ok(Self::Genre(value.to_lowercase())),
            ("year", "=") => parse_years(value),
            ("duration", "<") => parse_secs(value).map(Self::ShorterThan),
            ("duration", ">") => parse_secs(value).map(Self::LongerThan),
            (f @ ("rating" | "artist" | "genre" | "year" | "duration"), _) => {
                Err(format!("operator {op} is not valid for {f}"))
            }
            (f, _) => Err(format!("unknown field {f:?}")),
        }
    }

    /// True when `song` falls under this rule. A missing field never matches.
    #[must_use]
    pub fn matches(&self, song: &Child) -> bool {
        match self {
            Self::RatingIs(n) => song.user_rating == Some(*n),
            Self::RatingAtMost(n) => song.user_rating.is_some_and(|r| r <= *n),
            Self::Artist(a) => song.artist.as_ref().is_some_and(|s| s.to_lowercase() == *a),
            Self::Genre(g) => song.genre.as_ref().is_some_and(|s| s.to_lowercase() == *g),
            Self::Year(lo, hi) => song.year.is_some_and(|y| (*lo..=*hi).contains(&y)),
            Self::ShorterThan(n) => song.duration.is_some_and(|d| d < *n),
            Self::LongerThan(n) => song.duration.is_some_and(|d| d > *n),
        }
    }
}

fn parse_stars(v: &str) -> Result<u8, String> {
    match v.parse::<u8>() {
        Ok(n) if (1..=MAX_RATING).contains(&n) => Ok(n),
        _ => Err(format!("rating must be 1 to {MAX_RATING}, got {v:?}")),
    }
}

fn parse_secs(v: &str) -> Result<i32, String> {
    v.parse::<u32>()
        .ok()
        .and_then(|n| i32::try_from(n).ok())
        .ok_or_else(|| format!("seconds must be a whole number, got {v:?}"))
}

fn parse_year(v: &str) -> Result<i32, String> {
    v.trim()
        .parse::<u16>()
        .map(i32::from)
        .map_err(|_| format!("year must be a whole number, got {v:?}"))
}

fn parse_years(v: &str) -> Result<Rule, String> {
    let (lo, hi) = if let Some((a, b)) = v.split_once('-') {
        (parse_year(a)?, parse_year(b)?)
    } else {
        let y = parse_year(v)?;
        (y, y)
    };
    if lo > hi {
        return Err(format!("year range {lo}-{hi} is backwards"));
    }
    Ok(Rule::Year(lo, hi))
}

/// Rules from the config lines; an unparsable line is skipped.
#[must_use]
pub fn parse_rules(lines: &[String]) -> Vec<Rule> {
    lines.iter().filter_map(|l| Rule::parse(l).ok()).collect()
}

/// Result of [`filter_songs`].
#[derive(Debug)]
pub struct Filtered {
    /// Songs that survived, in their original order.
    pub songs: Vec<Child>,
    /// How many were dropped.
    pub removed: usize,
    /// Where the caller's `start` index lands in `songs`.
    pub start: Option<usize>,
}

/// Drop every song matching a rule, except the one at `exempt` (an explicit
/// pick). `start` moves to the first survivor at or after it, or to 0 when
/// none follows.
#[must_use]
pub fn filter_songs(
    rules: &[Rule],
    songs: Vec<Child>,
    exempt: Option<usize>,
    start: Option<usize>,
) -> Filtered {
    if rules.is_empty() {
        return Filtered {
            songs,
            removed: 0,
            start,
        };
    }
    let keep: Vec<bool> = songs
        .iter()
        .enumerate()
        .map(|(i, s)| exempt == Some(i) || !rules.iter().any(|r| r.matches(s)))
        .collect();
    let total = songs.len();
    let kept = keep.iter().filter(|k| **k).count();
    let start = start.map(|i| {
        let before = keep.iter().take(i).filter(|k| **k).count();
        if before < kept {
            before
        } else {
            0
        }
    });
    let songs = songs
        .into_iter()
        .zip(&keep)
        .filter_map(|(s, k)| k.then_some(s))
        .collect();
    Filtered {
        songs,
        removed: total - kept,
        start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(rating: Option<u8>, artist: &str, genre: &str, year: i32, secs: i32) -> Child {
        Child {
            id: format!("{artist}-{year}-{secs}"),
            artist: Some(artist.into()),
            genre: Some(genre.into()),
            year: Some(year),
            duration: Some(secs),
            user_rating: rating,
            ..Child::default()
        }
    }

    #[test]
    fn parses_every_field() {
        let cases = [
            ("rating = 1", Rule::RatingIs(1)),
            ("rating<=2", Rule::RatingAtMost(2)),
            ("  RATING  <=  5 ", Rule::RatingAtMost(5)),
            ("artist = The Band", Rule::Artist("the band".into())),
            ("genre=Podcast", Rule::Genre("podcast".into())),
            ("year = 1990-1999", Rule::Year(1990, 1999)),
            ("year = 1985", Rule::Year(1985, 1985)),
            ("duration < 30", Rule::ShorterThan(30)),
            ("duration > 600", Rule::LongerThan(600)),
        ];
        for (line, want) in cases {
            assert_eq!(Rule::parse(line), Ok(want), "{line}");
        }
    }

    #[test]
    fn rejects_bad_lines() {
        let bad = [
            "",
            "rating",
            "rating 1",
            "rating = 0",
            "rating = 6",
            "rating = x",
            "rating > 1",
            "rating <= ",
            "artist < x",
            "year = 1999-1990",
            "year = abc",
            "year = -5",
            "duration < -1",
            "duration = 5",
            "mood = sad",
        ];
        for line in bad {
            assert!(Rule::parse(line).is_err(), "{line:?} should not parse");
        }
    }

    #[test]
    fn parse_rules_skips_bad_lines() {
        let lines = ["rating <= 1".to_string(), "nonsense".to_string()];
        assert_eq!(parse_rules(&lines), vec![Rule::RatingAtMost(1)]);
    }

    #[test]
    fn matches_per_field() -> Result<(), Box<dyn std::error::Error>> {
        let s = song(Some(2), "The Band", "Rock", 1995, 200);
        let table = [
            ("rating = 2", true),
            ("rating = 3", false),
            ("rating <= 2", true),
            ("rating <= 1", false),
            ("artist = the band", true),
            ("artist = band", false),
            ("genre = ROCK", true),
            ("genre = jazz", false),
            ("year = 1990-1999", true),
            ("year = 1995", true),
            ("year = 2000-2010", false),
            ("duration < 201", true),
            ("duration < 200", false),
            ("duration > 199", true),
            ("duration > 200", false),
        ];
        for (line, want) in table {
            let rule = Rule::parse(line)?;
            assert_eq!(rule.matches(&s), want, "{line}");
        }
        Ok(())
    }

    #[test]
    fn missing_fields_never_match() -> Result<(), Box<dyn std::error::Error>> {
        let bare = Child::default();
        for line in [
            "rating = 1",
            "rating <= 5",
            "artist = x",
            "genre = x",
            "year = 0-9999",
            "duration < 99999",
            "duration > 0",
        ] {
            assert!(!Rule::parse(line)?.matches(&bare), "{line}");
        }
        Ok(())
    }

    #[test]
    fn filter_drops_matches_and_counts() {
        let rules = parse_rules(&["rating <= 1".into()]);
        let songs = vec![
            song(Some(1), "a", "g", 2000, 100),
            song(None, "b", "g", 2000, 100),
            song(Some(5), "c", "g", 2000, 100),
        ];
        let out = filter_songs(&rules, songs, None, None);
        assert_eq!(out.removed, 1);
        assert_eq!(out.songs.len(), 2);
        assert_eq!(out.songs[0].artist.as_deref(), Some("b"));
    }

    #[test]
    fn filter_keeps_exempt_pick_and_tracks_start() {
        let rules = parse_rules(&["rating <= 1".into()]);
        let mk = |r| song(Some(r), "a", "g", 2000, 100);
        let out = filter_songs(&rules, vec![mk(1), mk(1), mk(5)], Some(1), Some(1));
        assert_eq!(out.removed, 1);
        assert_eq!(out.songs.len(), 2);
        assert_eq!(out.start, Some(0));
    }

    #[test]
    fn filter_start_moves_to_first_survivor() {
        let rules = parse_rules(&["rating <= 1".into()]);
        let mk = |r| song(Some(r), "a", "g", 2000, 100);
        let out = filter_songs(&rules, vec![mk(5), mk(1), mk(1), mk(4)], None, Some(1));
        assert_eq!(out.start, Some(1));
        let none_after = filter_songs(&rules, vec![mk(5), mk(1), mk(1)], None, Some(1));
        assert_eq!(none_after.start, Some(0));
        let first_bad = filter_songs(&rules, vec![mk(1), mk(5)], None, Some(0));
        assert_eq!(first_bad.start, Some(0));
        assert_eq!(first_bad.songs.len(), 1);
    }

    #[test]
    fn no_rules_is_identity() {
        let songs = vec![song(Some(1), "a", "g", 2000, 100)];
        let out = filter_songs(&[], songs, None, Some(0));
        assert_eq!((out.removed, out.songs.len(), out.start), (0, 1, Some(0)));
    }
}
