//! Drawing the dialogs. What they hold, and what a key does to them, is
//! [`crate::modal`]'s business; the larger ones have a module each.

mod help;
mod settings;
mod track;

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, List, ListItem, ListState, Paragraph, Wrap},
};

use super::dialog::{
    Hint, MODAL_CHROME_H, centered_rect, danger_hint, hint, hint_height, modal_block,
    modal_inner_width, render_hints, wrapped_height,
};
use super::layout::cursor_spans_windowed;
use crate::app::PlaybackClock;
use crate::library::PlaylistId;
use crate::modal::{Modal, TextInput};
use crate::numeric::usize_to_u16_saturating;
use crate::theme::Theme;
use help::render_help;
use settings::render_settings;
use track::{render_edit_lyrics, render_edit_metadata};

/// Draws whichever dialog is open.
pub fn render_modal(
    frame: &mut Frame<'_>,
    modal: &Modal,
    clock: Option<PlaybackClock>,
    theme: &Theme,
) {
    match modal {
        Modal::Notify { message } => render_notification(frame, "Notice", message, theme),
        Modal::Help { scroll } => render_help(frame, *scroll, theme),
        Modal::About => render_about(frame, theme),
        Modal::ConfirmQuit => render_confirm(frame, "Quit audium?", theme),
        Modal::Menu { cursor } => render_menu(frame, *cursor, theme),
        Modal::ConfirmRemove { description, .. } => render_confirm(frame, description, theme),
        Modal::EditPlaylist { input, .. } => {
            render_text_input(
                frame,
                "Edit Playlist",
                input,
                &[hint("Enter / Esc", "save")],
                theme,
            );
        }
        Modal::NewPlaylist { input, add_track } => {
            let (title, create) = if add_track.is_some() {
                ("Add to New Playlist", "create & add")
            } else {
                ("New Playlist", "create")
            };
            render_text_input(
                frame,
                title,
                input,
                &[hint("Enter", create), hint("Esc", "cancel")],
                theme,
            );
        }
        Modal::AddToPlaylist {
            track_name,
            choices,
            cursor,
            ..
        } => render_playlist_picker(frame, track_name, choices, *cursor, theme),
        Modal::Settings(state) => render_settings(frame, state, theme),
        Modal::ShuffleView { view_name } => render_confirm(
            frame,
            &format!("Shuffle \"{view_name}\"? This will clear the current queue."),
            theme,
        ),
        Modal::EditMetadata {
            fields,
            active_field,
            ..
        } => render_edit_metadata(frame, fields, *active_field, theme),
        Modal::EditLyrics {
            track_id,
            track_name,
            textarea,
        } => {
            // only this track's clock means anything to its lyrics
            let elapsed = clock.filter(|c| c.track_id == *track_id).map(|c| c.elapsed);
            render_edit_lyrics(frame, textarea, track_name, elapsed, theme);
        }
    }
}

fn render_notification(frame: &mut Frame<'_>, title: &str, message: &str, theme: &Theme) {
    const WIDTH: u16 = 50;
    let hints = [hint("any key", "dismiss")];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);
    let msg_h = wrapped_height(message, modal_inner_width(WIDTH));

    let area = frame.area();
    let rect = centered_rect(WIDTH, msg_h + 1 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block(title, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(msg_h),  // message
            Constraint::Length(1),      // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Span::styled(message, Style::default().fg(theme.text)))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: false }),
        rows[0],
    );
    render_hints(frame, rows[2], &hints, theme);
}

fn render_confirm(frame: &mut Frame<'_>, description: &str, theme: &Theme) {
    const WIDTH: u16 = 52;
    let hints = [
        danger_hint("Y / Enter", "confirm"),
        hint("N / Esc", "cancel"),
    ];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);
    let msg_h = wrapped_height(description, modal_inner_width(WIDTH));

    let area = frame.area();
    let rect = centered_rect(WIDTH, msg_h + 1 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Confirm", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(msg_h),  // message
            Constraint::Length(1),      // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Span::styled(description, Style::default().fg(theme.text)))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        rows[0],
    );
    render_hints(frame, rows[2], &hints, theme);
}

fn render_text_input(
    frame: &mut Frame<'_>,
    title: &str,
    input: &TextInput,
    hints: &[Hint<'_>],
    theme: &Theme,
) {
    const WIDTH: u16 = 52;
    let hint_h = hint_height(hints, modal_inner_width(WIDTH), theme);

    let area = frame.area();
    let rect = centered_rect(WIDTH, 3 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block(title, theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),      // label
            Constraint::Length(1),      // input
            Constraint::Length(1),      // spacer
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Span::styled(
            "Enter name:",
            Style::default().fg(theme.text_dim),
        )),
        rows[0],
    );

    frame.render_widget(
        Paragraph::new(Line::from(cursor_spans_windowed(
            &input.value,
            input.cursor,
            rows[1].width as usize,
            theme,
        ))),
        rows[1],
    );

    render_hints(frame, rows[3], hints, theme);
}

fn render_playlist_picker(
    frame: &mut Frame<'_>,
    track_name: &str,
    choices: &[(PlaylistId, String)],
    cursor: usize,
    theme: &Theme,
) {
    const WIDTH: u16 = 52;
    let area = frame.area();
    // track name + spacer + one row per choice + gap + hints, plus the chrome.
    let hints = [
        hint("Enter", "add"),
        hint("j/k", "navigate"),
        hint("Esc", "cancel"),
    ];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);
    let height = (usize_to_u16_saturating(choices.len()) + 3 + hint_h + MODAL_CHROME_H)
        .min(area.height.saturating_sub(4));
    let rect = centered_rect(WIDTH, height, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Add to Playlist", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),      // track name
            Constraint::Length(1),      // spacer
            Constraint::Min(0),         // choices
            Constraint::Length(1),      // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Span::styled(
            format!("Track: {track_name}"),
            Style::default().fg(theme.text_dim),
        )),
        rows[0],
    );

    if choices.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "No playlists yet.",
                Style::default().fg(theme.subtle),
            )),
            rows[2],
        );
    } else {
        let items: Vec<ListItem<'_>> = choices
            .iter()
            .map(|(_, name)| ListItem::new(name.clone()))
            .collect();

        let mut list_state = ListState::default();
        list_state.select(Some(cursor));

        frame.render_stateful_widget(
            List::new(items)
                .highlight_style(theme.selection_style())
                .highlight_symbol("> "),
            rows[2],
            &mut list_state,
        );
    }

    render_hints(frame, rows[4], &hints, theme);
}

fn render_menu(frame: &mut Frame<'_>, cursor: usize, theme: &Theme) {
    // wide enough that the footer wraps to two rows, not three, which would
    // leave this small dialog bottom-heavy
    const WIDTH: u16 = 40;
    let area = frame.area();
    let hints = [
        hint("j/k", "navigate"),
        hint("Enter", "select"),
        hint("Esc", "close"),
    ];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);
    let rect = centered_rect(WIDTH, 4 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Menu", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let entries = ["Settings", "About", "Quit"];

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),      // Settings
            Constraint::Length(1),      // About
            Constraint::Length(1),      // Quit
            Constraint::Min(1),         // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    for (i, label) in entries.iter().enumerate() {
        let selected = cursor == i;
        let prefix = if selected {
            theme.glyphs().marker
        } else {
            "   "
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(prefix, Style::default().fg(theme.accent)),
                Span::styled(
                    *label,
                    if selected {
                        Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.text_dim)
                    },
                ),
            ])),
            rows[i],
        );
    }

    render_hints(frame, rows[4], &hints, theme);
}

fn render_about(frame: &mut Frame<'_>, theme: &Theme) {
    const WIDTH: u16 = 64;
    // pure ASCII, so it renders the same on every terminal
    const LOGO: [&str; 7] = [
        "                          mm     ##                       ",
        "                          ##     \"\"                       ",
        " m#####m  ##    ##   m###m##   ####     ##    ##  ####m##m",
        " \" mmm##  ##    ##  ##\"  \"##     ##     ##    ##  ## ## ##",
        "m##\"\"\"##  ##    ##  ##    ##     ##     ##    ##  ## ## ##",
        "##mmm###  ##mmm###  \"##mm###  mmm##mmm  ##mmm###  ## ## ##",
        " \"\"\"\" \"\"   \"\"\"\" \"\"    \"\"\" \"\"  \"\"\"\"\"\"\"\"   \"\"\"\" \"\"  \"\" \"\" \"\"",
    ];

    let hints = [hint("any key", "close")];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);

    let area = frame.area();
    // logo(7) + spacer + 4 meta rows + spacer, then the hints.
    let rect = centered_rect(WIDTH, 13 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("About", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),      // logo
            Constraint::Length(1),      // spacer
            Constraint::Length(1),      // version
            Constraint::Length(1),      // author
            Constraint::Length(1),      // license
            Constraint::Length(1),      // repo
            Constraint::Min(1),         // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    let logo: Vec<Line<'_>> = LOGO
        .iter()
        .map(|l| {
            Line::from(Span::styled(
                *l,
                Style::default()
                    .fg(theme.accent)
                    .add_modifier(Modifier::BOLD),
            ))
        })
        .collect();
    frame.render_widget(Paragraph::new(logo).alignment(Alignment::Center), rows[0]);

    let version = env!("CARGO_PKG_VERSION");
    let meta: [(&str, &str); 4] = [
        ("version", version),
        ("author", "takashialpha"),
        ("license", "GPL-3.0-or-later"),
        ("source", "github.com/takashialpha/audium"),
    ];

    for (i, (label, value)) in meta.iter().enumerate() {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(format!("{label:>8}  "), Style::default().fg(theme.subtle)),
                Span::styled(*value, Style::default().fg(theme.text)),
            ])),
            rows[2 + i],
        );
    }

    render_hints(frame, rows[7], &hints, theme);
}
