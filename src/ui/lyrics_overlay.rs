//! The lyrics overlay: synced lyrics follow playback with the current line
//! centred, plain lyrics scroll by hand.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Wrap},
};

use crate::modal::{Hint, hint, hint_height, modal_block, render_hints, wrapped_height};
use crate::numeric::usize_to_u16_saturating;
use crate::{app::AppState, library::TrackId, lyrics};

pub fn render_lyrics_overlay(frame: &mut Frame<'_>, state: &AppState, track_id: TrackId) {
    let Some(track) = state.library.track(track_id) else {
        return;
    };
    let lines = &state.lyrics_lines;
    if lines.is_empty() {
        return;
    }

    let area = frame.area();
    let width = (area.width * 2 / 3)
        .max(40)
        .min(area.width.saturating_sub(4));
    let height = (area.height / 2).max(8).min(area.height.saturating_sub(4));
    let rect = Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    };

    frame.render_widget(Clear, rect);

    let t = &state.theme;
    let title = format!("{} {}", t.glyphs().note, track.display());
    let block = modal_block(&title, t);

    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if inner.height == 0 {
        return;
    }

    let is_synced = lines.iter().any(|l| l.time_ms.is_some());
    // what moves the view is worth a hint; plain lyrics scroll by hand
    let hints: &[Hint<'_>] = if is_synced {
        &[hint("e", "edit"), hint("y", "close")]
    } else {
        &[hint("j/k", "scroll"), hint("e", "edit"), hint("y", "close")]
    };
    let hint_h = hint_height(hints, inner.width as usize, t);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),         // lyrics
            Constraint::Length(1),      // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);
    let text_rect = rows[0];

    render_hints(frame, rows[2], hints, t);

    let current = if is_synced {
        lyrics::active_idx(lines, state.elapsed())
    } else {
        None
    };

    // Long lines wrap rather than being cut at the border, so a lyric line can
    // take several rows: scrolling is counted in rows, from each line's
    // wrapped height, or the current line would drift off centre.
    let width = usize::from(text_rect.width);
    let starts: Vec<usize> = lines
        .iter()
        .scan(0usize, |row, l| {
            let start = *row;
            *row += usize::from(wrapped_height(&l.text, width));
            Some(start)
        })
        .collect();
    let total = starts
        .last()
        .zip(lines.last())
        .map_or(0, |(s, l)| s + usize::from(wrapped_height(&l.text, width)));
    let visible = usize::from(text_rect.height);
    let row_of = |i: usize| starts.get(i).copied().unwrap_or(0);

    let top = if is_synced {
        // auto-scroll keeps the current line centred
        current.map_or(0, |cur| {
            let mid = row_of(cur) + usize::from(wrapped_height(&lines[cur].text, width)) / 2;
            mid.saturating_sub(visible / 2)
        })
    } else {
        // manual scroll via j/k, a line at a time
        row_of(state.lyrics_scroll)
    }
    .min(total.saturating_sub(visible));

    let items: Vec<Line<'_>> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| {
            // sung, singing, still to come: the song's progress at a glance
            let style = match current {
                Some(cur) if i == cur => Style::default()
                    .fg(t.now_playing)
                    .add_modifier(Modifier::BOLD),
                Some(cur) if i < cur => Style::default().fg(t.subtle),
                _ if is_synced => Style::default().fg(t.text_dim),
                _ => Style::default().fg(t.text),
            };
            Line::from(Span::styled(l.text.as_str(), style))
        })
        .collect();

    frame.render_widget(
        Paragraph::new(items)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .scroll((usize_to_u16_saturating(top), 0)),
        text_rect,
    );
}
