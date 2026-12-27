//! The two editors for a track: its metadata, and its lyrics.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};
use std::time::Duration;

use crate::lyrics::format_stamp;
use crate::modal::{META_FIELDS, TextArea, TextInput};
use crate::numeric::usize_to_u16_saturating;
use crate::theme::Theme;
use crate::ui::dialog::{
    MODAL_CHROME_H, centered_rect, hint, hint_height, modal_block, modal_inner_width, render_hints,
};
use crate::ui::layout::{cursor_spans, cursor_spans_windowed, h_window, h_window_start, truncate};

// -- EditMetadata renderer --------------------------------------------------

const META_LABELS: [&str; META_FIELDS] = ["Name", "Artist", "Album"];

fn render_metadata_field(
    frame: &mut Frame<'_>,
    row: Rect,
    label: &str,
    input: &TextInput,
    is_active: bool,
    theme: &Theme,
) {
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(9), Constraint::Min(0)])
        .split(row);

    frame.render_widget(
        Paragraph::new(Span::styled(
            format!("{label:>7}  "),
            Style::default().fg(if is_active {
                theme.accent
            } else {
                theme.text_dim
            }),
        )),
        cols[0],
    );

    if is_active {
        frame.render_widget(
            Paragraph::new(Line::from(cursor_spans_windowed(
                &input.value,
                input.cursor,
                cols[1].width as usize,
                theme,
            ))),
            cols[1],
        );
    } else {
        // no cursor to follow, so a long value is marked clipped rather than
        // silently cut at the border
        let (text, style) = if input.value.is_empty() {
            ("-".to_string(), Style::default().fg(theme.subtle))
        } else {
            (
                truncate(&input.value, cols[1].width as usize),
                Style::default().fg(theme.text_dim),
            )
        };
        frame.render_widget(Paragraph::new(Span::styled(text, style)), cols[1]);
    }
}

fn render_edit_lyrics_button(frame: &mut Frame<'_>, row: Rect, active: bool, theme: &Theme) {
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                if active { theme.glyphs().marker } else { "   " },
                Style::default().fg(theme.accent),
            ),
            Span::styled(
                format!("Edit Lyrics {}", theme.glyphs().arrow_right),
                Style::default()
                    .fg(if active { theme.text } else { theme.text_dim })
                    .add_modifier(if active {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ])),
        row,
    );
}

pub fn render_edit_metadata(
    frame: &mut Frame<'_>,
    fields: &[TextInput; META_FIELDS],
    active_field: usize,
    theme: &Theme,
) {
    const WIDTH: u16 = 62;
    let area = frame.area();
    let hints = [
        hint("Tab", "next field"),
        hint("arrows", "move cursor"),
        hint("Esc / Enter", "close"),
    ];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);

    // derived from META_FIELDS rather than hardcoded, so it cannot drift out
    // of step with the field count
    let mut constraints = vec![Constraint::Length(1); META_FIELDS];
    constraints.extend([
        Constraint::Length(1),      // spacer
        Constraint::Length(1),      // Edit Lyrics -> button
        Constraint::Min(1),         // gap above the hints
        Constraint::Length(hint_h), // hints
    ]);
    let content_h = usize_to_u16_saturating(META_FIELDS) + 3;

    let rect = centered_rect(WIDTH, content_h + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Edit Track", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner);

    for (i, (label, input)) in META_LABELS.iter().zip(fields.iter()).enumerate() {
        render_metadata_field(frame, rows[i], label, input, active_field == i, theme);
    }

    // the button follows the fields and the spacer, so selecting it is
    // `active_field == META_FIELDS`, the index the key handler uses
    render_edit_lyrics_button(
        frame,
        rows[META_FIELDS + 1],
        active_field == META_FIELDS,
        theme,
    );
    render_hints(frame, rows[META_FIELDS + 3], &hints, theme);
}

// -- EditLyrics renderer ----------------------------------------------------

pub fn render_edit_lyrics(
    frame: &mut Frame<'_>,
    textarea: &TextArea,
    track_name: &str,
    elapsed: Option<Duration>,
    theme: &Theme,
) {
    let area = frame.area();
    let width = area.width.saturating_sub(8).max(40);
    let height = area.height.saturating_sub(4).max(12);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    // the title's own spaces, corners and a cell of air each side
    let title = truncate(
        &format!("Lyrics {} {track_name}", theme.glyphs().divider),
        usize::from(rect.width.saturating_sub(6)),
    );
    let block = modal_block(&title, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    // stamping is only offered while this track plays: any other clock would
    // put the wrong times on its lines
    let stamp = elapsed.map(|e| format!("stamp {}", format_stamp(e)));
    let mut hints = vec![hint("arrows", "navigate")];
    if let Some(stamp) = &stamp {
        hints.push(hint("Tab", stamp));
    }
    hints.extend([
        hint("PgUp/PgDn", "page"),
        hint("Home/End", "line start/end"),
        hint("Enter", "new line"),
        hint("Esc", "save"),
    ]);
    let hint_h = hint_height(&hints, inner.width as usize, theme);

    let splits = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),         // editor
            Constraint::Length(1),      // gap below the editor
            Constraint::Length(1),      // LRC format note
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    // not a keybinding, so it sits above the footer rather than inside it
    let note = if stamp.is_some() {
        "synced lyrics: press Tab as each line starts to stamp it"
    } else {
        "synced lyrics: prefix a line with [mm:ss.xx], or play the track and tap Tab"
    };
    frame.render_widget(
        Paragraph::new(Span::styled(note, Style::default().fg(theme.subtle)))
            .alignment(Alignment::Center),
        splits[2],
    );
    render_hints(frame, splits[3], &hints, theme);

    let visible = usize::from(splits[0].height);
    let scroll = textarea
        .cursor_row
        .saturating_sub(visible.saturating_sub(1))
        .min(textarea.lines.len().saturating_sub(visible));

    // every row shifts by the same amount as the cursor's, so a long line
    // stays in column with its neighbours instead of sliding alone
    let width = usize::from(splits[0].width);
    let cursor_line = textarea
        .lines
        .get(textarea.cursor_row)
        .map_or("", String::as_str);
    let h_scroll = h_window_start(cursor_line, textarea.cursor_col, width);

    let items: Vec<Line<'_>> = textarea
        .lines
        .iter()
        .enumerate()
        .skip(scroll)
        .take(visible)
        .map(|(row, line)| {
            let shown = h_window(line, h_scroll, width);
            if row == textarea.cursor_row {
                let col = shown
                    .char_indices()
                    .nth(
                        line[..textarea.cursor_col]
                            .chars()
                            .count()
                            .saturating_sub(h_scroll),
                    )
                    .map_or(shown.len(), |(i, _)| i);
                Line::from(cursor_spans(&shown, col, theme))
            } else {
                Line::from(Span::styled(shown, Style::default().fg(theme.text_dim)))
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(items), splits[0]);
}
