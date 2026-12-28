//! The help dialog, the one place the keys are advertised.

use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph},
};

use crate::numeric::usize_to_u16_saturating;
use crate::theme::Theme;
use crate::ui::dialog::{
    Hint, MODAL_CHROME_H, MODAL_PAD_X, centered_rect, hint, hint_height, modal_block, render_hints,
};

/// One titled group of keys.
struct HelpSection {
    title: &'static str,
    keys: &'static [(&'static str, &'static str)],
}

/// Grouped by intent, not by which key is free, and every group titled: an
/// anonymous blank line shows that a break exists but never what it means.
const HELP: &[HelpSection] = &[
    HelpSection {
        title: "Getting around",
        keys: &[
            ("Tab / S-Tab", "Next / previous panel"),
            ("j / k", "Move cursor"),
            ("g / G", "Jump to top / bottom"),
            ("PgUp / PgDn", "Page up / down"),
            ("Enter", "Open / play selection"),
            ("J / K", "Move item down / up"),
            ("/", "Filter the track list"),
        ],
    },
    HelpSection {
        title: "Playback",
        keys: &[
            ("Space", "Play / pause"),
            ("n / N", "Next / previous track"),
            ("Left / Right", "Seek backward / forward"),
            ("+ / -", "Volume up / down"),
            ("[ / ]", "Speed down / up"),
            ("l", "Cycle loop mode"),
        ],
    },
    HelpSection {
        title: "Lyrics",
        keys: &[
            ("y", "Show / hide the overlay"),
            ("e", "Edit them (from the overlay)"),
            ("Tab", "Stamp the line (in the editor)"),
        ],
    },
    HelpSection {
        title: "Queue",
        keys: &[
            ("a", "Add selection to queue"),
            ("z", "Shuffle view into queue"),
            ("d", "Remove from queue"),
            ("D", "Clear the queue"),
        ],
    },
    HelpSection {
        title: "Library",
        keys: &[
            ("f", "Import files"),
            ("c", "Create a playlist"),
            ("p", "Add track to a playlist"),
            ("e", "Edit track / playlist"),
            ("d", "Delete track / playlist"),
        ],
    },
    HelpSection {
        title: "Application",
        keys: &[
            ("m / Esc", "Menu, settings and about"),
            ("?", "Toggle this help"),
            ("q", "Quit"),
        ],
    },
];

/// Renders one section as `title` then its keys, indented under it.
///
/// Keys are left-aligned at a fixed indent, so each starts on the same column
/// and sits under its heading; right-aligning would line up the descriptions
/// alone, leaving a ragged edge down the middle. The width is per column:
/// sharing one would size the single-letter side to fit `Tab / S-Tab`.
fn help_lines<'a>(sections: &[&'a HelpSection], theme: &Theme) -> Vec<Line<'a>> {
    let key_w = sections
        .iter()
        .flat_map(|s| s.keys.iter())
        .map(|(k, _)| k.chars().count())
        .max()
        .unwrap_or(0);

    let mut lines = Vec::new();
    for (i, section) in sections.iter().enumerate() {
        if i > 0 {
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled(
            section.title,
            Style::default()
                .fg(theme.accent)
                .add_modifier(Modifier::BOLD),
        )));
        for (key, desc) in section.keys {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {key:<key_w$}   "),
                    Style::default().fg(theme.text),
                ),
                Span::styled(*desc, Style::default().fg(theme.text_dim)),
            ]));
        }
    }
    lines
}

/// Splits the sections into two balanced columns, or one if the terminal is
/// too narrow for two.
fn help_columns() -> (Vec<&'static HelpSection>, Vec<&'static HelpSection>) {
    let all: Vec<&HelpSection> = HELP.iter().collect();
    // balance by rendered height, taking the smallest difference rather than
    // the first split past halfway, which can land further apart than stopping
    // short of it
    let rows = |s: &HelpSection| s.keys.len() + 2;
    let total: usize = all.iter().map(|s| rows(s)).sum();
    let mut used = 0;
    let mut best = (usize::MAX, 1);
    for (i, section) in all.iter().enumerate() {
        used += rows(section);
        let diff = used.abs_diff(total - used);
        if diff < best.0 {
            best = (diff, i + 1);
        }
    }
    let (left, right) = all.split_at(best.1.min(all.len()));
    (left.to_vec(), right.to_vec())
}

/// Blank columns between the two key columns.
const HELP_COL_GAP: u16 = 4;

/// Widest rendered line in a block.
fn lines_width(lines: &[Line<'_>]) -> u16 {
    usize_to_u16_saturating(lines.iter().map(Line::width).max().unwrap_or(0))
}

pub fn render_help(frame: &mut Frame<'_>, scroll: usize, theme: &Theme) {
    let area = frame.area();

    // laid out first, then sized to what they measure: a fixed width would
    // leave the right column floating in dead space, its keys single letters
    let (left_sections, right_sections) = help_columns();
    let left = help_lines(&left_sections, theme);
    let right = help_lines(&right_sections, theme);
    let (left_w, right_w) = (lines_width(&left), lines_width(&right));

    let chrome = 2 + 2 * MODAL_PAD_X;
    let two_col = !right.is_empty() && left_w + HELP_COL_GAP + right_w + chrome <= area.width;

    let (body_lines, content_w) = if two_col {
        (left.len().max(right.len()), left_w + HELP_COL_GAP + right_w)
    } else {
        // too narrow to sit side by side
        (0, left_w.max(right_w))
    };

    let hints = [hint("j/k", "scroll"), hint("any key", "close")];
    let hint_h = hint_height(&hints, usize::from(content_w), theme);

    let width = (content_w + chrome).min(area.width.saturating_sub(2));

    // clamped to the terminal: scrolling beats being silently cut off
    let stacked: Vec<Line<'_>>;
    let (lines_len, single) = if two_col {
        (body_lines, None)
    } else {
        let all: Vec<&HelpSection> = HELP.iter().collect();
        stacked = help_lines(&all, theme);
        (stacked.len(), Some(&stacked))
    };

    let max_h = area.height.saturating_sub(2);
    let fixed = hint_h + 1 + MODAL_CHROME_H;
    let height = (usize_to_u16_saturating(lines_len) + fixed).min(max_h);
    let visible = usize::from(height.saturating_sub(fixed));
    let scrollable = lines_len > visible;
    let scroll = if scrollable {
        usize_to_u16_saturating(scroll.min(lines_len - visible))
    } else {
        0
    };

    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = modal_block("Help", theme);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(hint_h),
        ])
        .split(inner);

    if let Some(all) = single {
        frame.render_widget(Paragraph::new(all.clone()).scroll((scroll, 0)), rows[0]);
    } else {
        // fixed left column: halving would strand one side short of the border
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Length(left_w + HELP_COL_GAP),
                Constraint::Min(0),
            ])
            .split(rows[0]);
        frame.render_widget(Paragraph::new(left).scroll((scroll, 0)), cols[0]);
        frame.render_widget(Paragraph::new(right).scroll((scroll, 0)), cols[1]);
    }

    // the scroll hint would be a lie when everything already fits
    let shown: Vec<Hint<'_>> = if scrollable {
        hints.to_vec()
    } else {
        vec![hint("any key", "close")]
    };
    render_hints(frame, rows[2], &shown, theme);
}
