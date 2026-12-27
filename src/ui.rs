//! Drawing. Everything here reads the app's state and changes none of it, and
//! nothing the app does depends on it.

mod dialog;
mod filepicker;
mod layout;
mod lyrics_overlay;
mod modal;
mod overlay;
mod player_bar;
mod queue;
mod sidebar;
mod tracklist;

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use crate::app::AppState;

const TOP_BAR_HEIGHT: u16 = 1;

/// Width from which the sidebar goes beside the lists. Any less and a track has
/// no room left for its artist next to its title.
const SIDE_BY_SIDE: u16 = 63;

/// Top-bar segments: name flush left, tagline centred, hint flush right.
const BAR_NAME: &str = " audium";
const BAR_TAGLINE: &str = "terminal music app";
const BAR_HINT: &str = "[?] help ";

pub fn render(frame: &mut Frame<'_>, state: &AppState) {
    let area = frame.area();

    frame.render_widget(
        Block::default().style(state.theme.apply_bg(Style::default())),
        area,
    );

    // with nothing playing the bar has nothing to report, so it yields its
    // rows to the lists
    let player_h = if state.now_playing.is_some() {
        player_bar::PLAYER_BAR_H
    } else {
        0
    };

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(TOP_BAR_HEIGHT),
            Constraint::Min(0),
            Constraint::Length(player_h),
        ])
        .split(area);

    render_top_bar(frame, vertical[0], state);

    render_body(frame, state, vertical[1]);
    if player_h > 0 {
        player_bar::render_player_bar(frame, state, vertical[2]);
    }
    overlay::render_overlay(frame, state);
}

/// The panels: the sidebar beside the tracks and the queue, or, where the two
/// would leave each other no room, whichever of them is in use.
///
/// The tracks are there either way, being what the sidebar points at.
fn render_body(frame: &mut Frame<'_>, state: &AppState, area: Rect) {
    if area.width >= SIDE_BY_SIDE {
        let [side, content] =
            Layout::horizontal([Constraint::Length(sidebar::WIDTH), Constraint::Min(0)])
                .areas(area);
        sidebar::render_sidebar(frame, state, side);
        render_lists(frame, state, content);
    } else if state.focus.is_sidebar() {
        let height = sidebar::height(state).min(area.height / 2);
        let [side, tracks] =
            Layout::vertical([Constraint::Length(height), Constraint::Min(0)]).areas(area);
        sidebar::render_sidebar(frame, state, side);
        tracklist::render_tracklist(frame, state, tracks);
    } else {
        render_lists(frame, state, area);
    }
}

fn render_lists(frame: &mut Frame<'_>, state: &AppState, area: Rect) {
    let [tracks, queue] =
        Layout::vertical([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(area);
    tracklist::render_tracklist(frame, state, tracks);
    queue::render_queue(frame, state, queue);
}

/// Name flush left, tagline centred against the *whole* bar, one hint flush
/// right. `?` is the only shortcut advertised: it lists every binding there
/// is, so repeating a handful beside it would only add noise.
fn render_top_bar(frame: &mut Frame<'_>, area: Rect, state: &AppState) {
    let t = &state.theme;
    let width = area.width as usize;
    // centred on the bar, not on the space left after the name, which would
    // drift whenever either end changed length
    let tagline_start = width.saturating_sub(BAR_TAGLINE.len()) / 2;
    let lead = tagline_start.saturating_sub(BAR_NAME.len());
    let trail = width.saturating_sub(BAR_NAME.len() + lead + BAR_TAGLINE.len() + BAR_HINT.len());

    // too narrow for all three: keep the ends, drop the tagline
    let spans = if lead == 0 || trail == 0 {
        let gap = width.saturating_sub(BAR_NAME.len() + BAR_HINT.len());
        vec![
            Span::styled(
                BAR_NAME,
                Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(gap)),
            Span::styled(BAR_HINT, Style::default().fg(t.subtle)),
        ]
    } else {
        vec![
            Span::styled(
                BAR_NAME,
                Style::default().fg(t.accent).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" ".repeat(lead)),
            Span::styled(BAR_TAGLINE, Style::default().fg(t.text_dim)),
            Span::raw(" ".repeat(trail)),
            Span::styled(BAR_HINT, Style::default().fg(t.subtle)),
        ]
    };

    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(t.apply_bg(Style::default())),
        area,
    );
}
