//! Styled song-row line builders shared by pages.

use crate::subsonic::models::{Child, MAX_RATING};
use crate::ui::theme::ThemeColors;

use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};

/// Compact rating tag for song rows, e.g. ` 4/5`; empty when unrated.
///
/// ```
/// use ferrosonic::subsonic::models::Child;
/// use ferrosonic::ui::styled_lines::rating_suffix;
/// let c = Child { user_rating: Some(4), ..Default::default() };
/// assert_eq!(rating_suffix(&c), " 4/5");
/// assert_eq!(rating_suffix(&Child::default()), "");
/// ```
#[must_use]
pub fn rating_suffix(song: &Child) -> String {
    song.user_rating
        .map_or_else(String::new, |r| format!(" {r}/{MAX_RATING}"))
}

/// Styled row for a song with its artist name shown.
#[must_use]
pub fn get_song_with_artist_line<'a>(
    song: &Child,
    is_selected: bool,
    is_playing: bool,
    colors: &ThemeColors,
) -> Line<'a> {
    let is_starred = song.starred.is_some();

    let star_indicator = if is_starred { "★ " } else { "  " };
    let indicator = if is_playing { "▶ " } else { "  " };

    let (title_color, artist_color, duration_color) = get_colors(is_selected, is_playing, colors);
    let artist = song.artist.as_deref().unwrap_or("n/a");

    let line = Line::from(vec![
        Span::styled(indicator.to_string(), Style::default().fg(colors.playing)),
        Span::styled(
            star_indicator.to_string(),
            Style::default().fg(colors.playing),
        ),
        Span::styled(song.title.clone(), Style::default().fg(title_color)),
        Span::styled(format!(" - {artist}"), Style::default().fg(artist_color)),
        Span::styled(
            format!(" [{}]", song.format_duration()),
            Style::default().fg(duration_color),
        ),
        Span::styled(rating_suffix(song), Style::default().fg(duration_color)),
    ]);

    line
}

/// Styled row for a song without the artist name.
#[must_use]
pub fn get_song_without_artist_line<'a>(
    song: &Child,
    is_selected: bool,
    is_playing: bool,
    has_multiple_discs: bool,
    colors: &ThemeColors,
) -> Line<'a> {
    let is_starred = song.starred.is_some();

    let star_indicator = if is_starred { "★ " } else { "  " };
    let indicator = if is_playing { "▶ " } else { "  " };

    let (title_color, track_color, duration_color) = get_colors(is_selected, is_playing, colors);

    let track = if has_multiple_discs {
        match (song.disc_number, song.track) {
            (Some(d), Some(t)) => format!("{d}.{t:02}. "),
            (None, Some(t)) => format!("{t:02}. "),
            _ => String::new(),
        }
    } else {
        song.track.map_or_else(String::new, |t| format!("{t:02}. "))
    };

    let duration = song.format_duration();
    let title = song.title.clone();

    let line = Line::from(vec![
        Span::styled(indicator.to_string(), Style::default().fg(colors.playing)),
        Span::styled(
            star_indicator.to_string(),
            Style::default().fg(colors.playing),
        ),
        Span::styled(track, Style::default().fg(track_color)),
        Span::styled(title, Style::default().fg(title_color)),
        Span::styled(
            format!(" [{duration}]"),
            Style::default().fg(duration_color),
        ),
        Span::styled(rating_suffix(song), Style::default().fg(duration_color)),
    ]);
    line
}

const fn get_colors(
    is_selected: bool,
    is_playing: bool,
    colors: &ThemeColors,
) -> (Color, Color, Color) {
    if is_selected {
        (
            colors.highlight_fg,
            colors.highlight_fg,
            colors.highlight_fg,
        )
    } else if is_playing {
        (colors.playing, colors.muted, colors.muted)
    } else {
        (colors.song, colors.muted, colors.muted)
    }
}
