//! What every dialog is built from: the frame and its padding, the key hints
//! along the bottom, and the arithmetic that sizes one to its contents.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Padding, Paragraph},
};

use super::layout::str_width;
use crate::numeric::usize_to_u16_saturating;
use crate::theme::Theme;

/// A rectangle of this size in the middle of `area`, or as much as fits.
pub fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x + area.width.saturating_sub(width) / 2;
    let y = area.y + area.height.saturating_sub(height) / 2;
    Rect {
        x,
        y,
        width: width.min(area.width),
        height: height.min(area.height),
    }
}

/// Every modal is inset by [`MODAL_PAD_X`] columns and [`MODAL_PAD_Y`] rows on
/// all four sides. Applying it here rather than per renderer is what keeps the
/// gap identical across dialogs: a renderer lays out content, never margins.
///
/// So a modal's height is `content rows + 2 borders + 2 * MODAL_PAD_Y`, and
/// its usable width is `width - 2 - 2 * MODAL_PAD_X`.
pub const MODAL_PAD_X: u16 = 2;
const MODAL_PAD_Y: u16 = 1;

/// Rows and columns a modal spends on its border plus the inset above.
pub const MODAL_CHROME_H: u16 = 2 + 2 * MODAL_PAD_Y;

// -- Dialog hint footer -----------------------------------------------------

/// One key hint in a dialog footer.
#[derive(Clone, Copy)]
pub struct Hint<'a> {
    key: &'a str,
    action: &'a str,
    /// Rendered in the danger color: this key destroys something.
    danger: bool,
}

/// A hint for an ordinary key.
pub const fn hint<'a>(key: &'a str, action: &'a str) -> Hint<'a> {
    Hint {
        key,
        action,
        danger: false,
    }
}

/// A [`hint`] for a key that destroys something.
pub const fn danger_hint<'a>(key: &'a str, action: &'a str) -> Hint<'a> {
    Hint {
        key,
        action,
        danger: true,
    }
}

/// Renders a dialog's hints as `[key] action` pairs joined by the theme
/// separator, e.g. `[Tab] next field  -  [Esc] close`.
///
/// The brackets carry the key/action boundary; spacing alone cannot tell a gap
/// *within* a pair from one *between* two, and color dies on a monochrome tty.
/// Wraps at whole pairs, so size the dialog with [`hint_height`] first.
fn hint_lines<'a>(hints: &[Hint<'a>], width: usize, theme: &Theme) -> Vec<Line<'a>> {
    let sep = theme.glyphs().sep;
    let sep_w = sep.chars().count();
    let action_style = Style::default().fg(theme.subtle);

    let mut lines: Vec<Line<'a>> = Vec::new();
    let mut spans: Vec<Span<'a>> = Vec::new();
    let mut used = 0usize;

    for h in hints {
        let pair_w = h.key.chars().count() + h.action.chars().count() + 3; // "[k] a"
        let needed = if spans.is_empty() {
            pair_w
        } else {
            pair_w + sep_w
        };

        if !spans.is_empty() && used + needed > width {
            lines.push(Line::from(std::mem::take(&mut spans)));
            used = 0;
        }
        if !spans.is_empty() {
            spans.push(Span::styled(sep, action_style));
            used += sep_w;
        }

        let key_style = if h.danger {
            Style::default()
                .fg(theme.danger)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.accent)
        };
        spans.push(Span::styled(format!("[{}]", h.key), key_style));
        spans.push(Span::styled(format!(" {}", h.action), action_style));
        used += pair_w;
    }

    if !spans.is_empty() {
        lines.push(Line::from(spans));
    }
    lines
}

/// Rows [`hint_lines`] will occupy at `width`.
pub fn hint_height(hints: &[Hint<'_>], width: usize, theme: &Theme) -> u16 {
    usize_to_u16_saturating(hint_lines(hints, width, theme).len())
}

/// Draws the hint footer centred in `area`. Every dialog puts it at the
/// bottom; see the UI conventions in CONTRIBUTING.md.
pub fn render_hints(frame: &mut Frame<'_>, area: Rect, hints: &[Hint<'_>], theme: &Theme) {
    frame.render_widget(
        Paragraph::new(hint_lines(hints, area.width as usize, theme)).alignment(Alignment::Center),
        area,
    );
}

/// Rows `text` occupies once wrapped to `width`, so a dialog is sized from
/// its message rather than a fixed guess. Greedy, matching `Paragraph`.
pub fn wrapped_height(text: &str, width: usize) -> u16 {
    if width == 0 {
        return 1;
    }
    let mut rows = 1usize;
    let mut used = 0usize;
    for word in text.split_whitespace() {
        let w = str_width(word);
        if used > 0 && used + 1 + w > width {
            rows += 1;
            used = 0;
        }
        // a word wider than the line is broken across as many rows as it needs
        if w > width {
            let extra = (w - 1) / width;
            rows += extra;
            used = w - extra * width;
        } else {
            used += if used == 0 { w } else { 1 + w };
        }
    }
    usize_to_u16_saturating(rows)
}

/// Usable content width inside a modal of total width `w`.
pub const fn modal_inner_width(w: u16) -> usize {
    (w.saturating_sub(2 + 2 * MODAL_PAD_X)) as usize
}

/// The frame of a dialog, padding included.
pub fn modal_block<'a>(title: &'a str, theme: &Theme) -> Block<'a> {
    Block::default()
        .padding(Padding::new(
            MODAL_PAD_X,
            MODAL_PAD_X,
            MODAL_PAD_Y,
            MODAL_PAD_Y,
        ))
        .title(format!(" {title} "))
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent))
        .style(theme.apply_bg(Style::default()))
}
