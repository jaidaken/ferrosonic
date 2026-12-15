//! Lyrics view: replaces the page content while open.

use ratatui::{
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Paragraph},
    Frame,
};

use crate::app::lyrics::LyricsLoad;
use crate::app::state::AppState;
use crate::subsonic::models::Lyrics;
use crate::ui::theme::ThemeColors;

/// Render the lyrics view for the playing song.
pub fn render(frame: &mut Frame<'_>, area: Rect, state: &mut AppState<'_>) {
    let colors = *state.client.settings_state.theme_colors();
    let song = state.daemon.now_playing.song.as_ref();
    let title = song.map_or_else(
        || " Lyrics ".to_string(),
        |s| match s.artist.as_deref() {
            Some(a) if !a.is_empty() => format!(" Lyrics - {a} - {} ", s.title),
            _ => format!(" Lyrics - {} ", s.title),
        },
    );
    let block = Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::default().fg(colors.border_focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let notice = |text: &str| {
        Paragraph::new(text.to_string())
            .alignment(Alignment::Center)
            .style(Style::default().fg(colors.muted))
    };
    let Some(song) = song.filter(|s| !s.is_radio()) else {
        frame.render_widget(
            notice("No lyrics: nothing from the library is playing"),
            inner,
        );
        return;
    };
    let scroll = state.client.lyrics.scroll;
    let shown = match state.client.lyrics.get(&song.id) {
        None | Some(LyricsLoad::Loading) => {
            frame.render_widget(notice("Loading lyrics..."), inner);
            return;
        }
        Some(LyricsLoad::Missing) => {
            frame.render_widget(notice("No lyrics for this song"), inner);
            return;
        }
        Some(LyricsLoad::Failed) => {
            frame.render_widget(
                notice("Could not load lyrics (reopen with y to retry)"),
                inner,
            );
            return;
        }
        Some(LyricsLoad::Ready(lyrics)) => draw_lines(
            frame,
            inner,
            lyrics,
            state.daemon.now_playing.position,
            scroll,
            &colors,
        ),
    };
    state.client.lyrics.scroll = shown;
}

/// Draw the lines; returns the scroll offset the view actually used.
fn draw_lines(
    frame: &mut Frame<'_>,
    area: Rect,
    lyrics: &Lyrics,
    position: f64,
    scroll: usize,
    colors: &ThemeColors,
) -> usize {
    let rows = usize::from(area.height);
    if lyrics.synced {
        let current = lyrics.current_line(position);
        let anchor = current.unwrap_or(0);
        let blank = (rows / 2).saturating_sub(anchor);
        let top = anchor.saturating_sub(rows / 2);
        let lines: Vec<Line<'_>> = std::iter::repeat_n(Line::default(), blank)
            .chain(
                lyrics
                    .line
                    .iter()
                    .enumerate()
                    .skip(top)
                    .take(rows.saturating_sub(blank))
                    .map(|(i, l)| {
                        let style = match current {
                            Some(c) if i == c => Style::default()
                                .fg(colors.playing)
                                .add_modifier(Modifier::BOLD),
                            Some(c) if i < c => Style::default().fg(colors.played),
                            _ => Style::default().fg(colors.song),
                        };
                        Line::styled(l.value.as_str(), style)
                    }),
            )
            .collect();
        frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), area);
        return scroll;
    }
    let used = scroll.min(lyrics.line.len().saturating_sub(rows));
    let lines: Vec<Line<'_>> = lyrics
        .line
        .iter()
        .skip(used)
        .take(rows)
        .map(|l| Line::styled(l.value.as_str(), Style::default().fg(colors.song)))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
    used
}
