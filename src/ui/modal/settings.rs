//! The settings dialog: a row to each preference, and what the selected one does.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap},
};

use crate::modal::{
    SET_COLOR_MODE, SET_RESUME, SET_SEEK, SET_THEME, SET_TRANSPARENCY, SET_VOLUME, SettingsState,
};
use crate::settings::ColorMode;
use crate::theme::{Theme, console_themes, themes};
use crate::ui::dialog::{
    MODAL_CHROME_H, centered_rect, hint, hint_height, modal_block, modal_inner_width, render_hints,
};
use crate::ui::layout::format_duration;

pub fn render_settings(frame: &mut Frame<'_>, view: &SettingsState, theme: &Theme) {
    const WIDTH: u16 = 60;
    let truecolor = view.color_mode.truecolor(view.detected_truecolor);
    let area = frame.area();
    let hints = [
        hint("j/k", "select"),
        hint("h/l", "adjust"),
        hint("Enter / Esc", "close"),
    ];
    let hint_h = hint_height(&hints, modal_inner_width(WIDTH), theme);
    // 6xrow(3) + footnote(2) + gap(1), then hints. The inset above the first
    // row is the modal's own padding, not a spacer row.
    let rect = centered_rect(WIDTH, 21 + hint_h + MODAL_CHROME_H, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Settings", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),      // volume
            Constraint::Length(3),      // seek
            Constraint::Length(3),      // resume
            Constraint::Length(3),      // color mode
            Constraint::Length(3),      // theme
            Constraint::Length(3),      // transparency
            Constraint::Length(2),      // footnote (wraps to 2 lines)
            Constraint::Min(1),         // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);

    render_settings_row(
        frame,
        rows[0],
        "Default volume",
        view.cursor == SET_VOLUME,
        volume_bar(view.volume_pct, theme),
        theme,
    );
    render_settings_row(
        frame,
        rows[1],
        "Seek step",
        view.cursor == SET_SEEK,
        seek_display(view.seek_secs, theme),
        theme,
    );
    render_settings_row(
        frame,
        rows[2],
        "Resume playback",
        view.cursor == SET_RESUME,
        toggle_display(if view.resume_playback { "on" } else { "off" }, theme),
        theme,
    );
    render_settings_row(
        frame,
        rows[3],
        "Color mode",
        view.cursor == SET_COLOR_MODE,
        color_mode_display(view.color_mode, view.detected_truecolor, theme),
        theme,
    );

    // both modes have themes; only transparency depends on truecolor
    let theme_name = if truecolor {
        themes()[view.preview_theme_idx].name
    } else {
        console_themes()[view.preview_console_idx].name
    };
    let theme_value = theme_cycle_display(theme_name, theme);
    render_settings_row(
        frame,
        rows[4],
        "Theme",
        view.cursor == SET_THEME,
        theme_value,
        theme,
    );

    let transparency_value = if truecolor {
        toggle_display(if view.transparent { "on" } else { "off" }, theme)
    } else {
        locked_display("unavailable", theme)
    };
    render_settings_row(
        frame,
        rows[5],
        "Terminal transparency",
        view.cursor == SET_TRANSPARENCY,
        transparency_value,
        theme,
    );

    // locked rows cannot be selected, so the color-mode row's description
    // carries the override hint
    frame.render_widget(
        Paragraph::new(Span::styled(
            settings_row_description(view.cursor, truecolor),
            Style::default().fg(theme.text_dim),
        ))
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true }),
        rows[6],
    );

    render_hints(frame, rows[8], &hints, theme);
}

/// One-line description of a settings row, shown in the footnote when selected.
const fn settings_row_description(cursor: usize, truecolor: bool) -> &'static str {
    match cursor {
        SET_VOLUME => "Volume applied each time audium starts.",
        SET_SEEK => "How far the seek keys jump, in seconds.",
        SET_RESUME => "Reopen with the last queue and position, paused. Off forgets it.",
        SET_COLOR_MODE if truecolor => {
            "Auto detects truecolor support. Switch to 16-color only if your terminal does not truly support it."
        }
        SET_COLOR_MODE => {
            "Auto detects truecolor support. Switch to Truecolor only if your terminal actually supports it."
        }
        SET_THEME if truecolor => "Color scheme for the interface.",
        SET_THEME => "Color scheme built from your terminal's own 16 colors.",
        SET_TRANSPARENCY if truecolor => {
            "Shows the terminal background through the UI. Best with a transparent or blurred terminal."
        }
        // SET_TRANSPARENCY, 16-color
        _ => "Console themes already leave the background untouched, so there is nothing to blend.",
    }
}

fn render_settings_row<'a>(
    frame: &mut Frame<'_>,
    area: Rect,
    label: &'a str,
    selected: bool,
    value_line: Line<'a>,
    theme: &Theme,
) {
    let row_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(if selected { theme.accent } else { theme.subtle }));
    let row_inner = row_block.inner(area);
    frame.render_widget(row_block, area);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(0), Constraint::Length(24)])
        .split(row_inner);

    frame.render_widget(
        Paragraph::new(Span::styled(
            label,
            Style::default().fg(if selected { theme.text } else { theme.text_dim }),
        )),
        cols[0],
    );
    frame.render_widget(
        Paragraph::new(value_line).alignment(Alignment::Right),
        cols[1],
    );
}

/// Wraps a row's value span(s) between the left/right cycle arrows.
fn cycle_line(middle: Vec<Span<'static>>, theme: &Theme) -> Line<'static> {
    let g = theme.glyphs();
    let arrow = Style::default().fg(theme.subtle);
    let mut spans = Vec::with_capacity(middle.len() + 4);
    spans.push(Span::styled(g.arrow_left, arrow));
    spans.push(Span::raw("  "));
    spans.extend(middle);
    spans.push(Span::raw("  "));
    spans.push(Span::styled(g.arrow_right, arrow));
    Line::from(spans)
}

/// A bold value styled with `color`, the common middle of most cycle rows.
fn cycle_value(value: &str, color: Color, theme: &Theme) -> Line<'static> {
    cycle_line(
        vec![Span::styled(
            value.to_owned(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        )],
        theme,
    )
}

fn volume_bar(pct: u32, theme: &Theme) -> Line<'static> {
    let filled = (pct / 10) as usize;
    let empty = 10usize.saturating_sub(filled);
    let g = theme.glyphs();
    let bar = g.bar_fill.repeat(filled) + &g.bar_empty.repeat(empty);
    cycle_line(
        vec![
            Span::styled(bar, Style::default().fg(theme.accent)),
            Span::styled(
                format!(" {pct:>3}%"),
                Style::default().fg(theme.text).add_modifier(Modifier::BOLD),
            ),
        ],
        theme,
    )
}

fn seek_display(secs: u64, theme: &Theme) -> Line<'static> {
    cycle_value(&format_duration(secs), theme.text, theme)
}

fn theme_cycle_display(name: &str, theme: &Theme) -> Line<'static> {
    cycle_value(name, theme.accent, theme)
}

/// The color-mode value. `Auto` names what it resolved to (`auto (truecolor)`)
/// so the detected capability shows on the row rather than in a banner; a
/// forced mode shows its own name, which reads as deliberate beside `auto`.
fn color_mode_display(mode: ColorMode, detected: bool, theme: &Theme) -> Line<'static> {
    let text = if matches!(mode, ColorMode::Auto) {
        let resolved = if mode.truecolor(detected) {
            "truecolor"
        } else {
            "16-color"
        };
        format!("auto ({resolved})")
    } else {
        mode.label().to_string()
    };
    cycle_value(&text, theme.accent, theme)
}

fn toggle_display(value: &str, theme: &Theme) -> Line<'static> {
    let col = if value == "on" {
        theme.now_playing
    } else {
        theme.text_dim
    };
    cycle_value(value, col, theme)
}

/// A dimmed, non-interactive value shown for rows locked by the console fallback.
fn locked_display(value: &'static str, theme: &Theme) -> Line<'static> {
    Line::from(Span::styled(value, Style::default().fg(theme.subtle)))
}
