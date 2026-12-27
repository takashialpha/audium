//! Drawing the import dialog.

use ratatui::{
    Frame,
    layout::{Alignment, Constraint, Direction, Layout},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, List, ListItem, ListState},
};

use super::dialog::{centered_rect, hint, hint_height, modal_block, render_hints};
use super::layout::truncate;
use crate::filepicker::FilePicker;
use crate::theme::Theme;

pub fn render_filepicker(frame: &mut Frame<'_>, picker: &FilePicker, theme: &Theme) {
    let area = frame.area();
    let width = area.width.min(70);
    let height = area.height.saturating_sub(4).min(30);
    let rect = centered_rect(width, height, area);

    frame.render_widget(Clear, rect);

    // icon (<=3 cols) + surrounding spaces (3) + corners (2) = 8 overhead
    let path_max = usize::from(width.saturating_sub(8));
    let path_str = picker.current_dir.to_string_lossy();
    let title = format!(
        " {} {} ",
        theme.glyphs().folder,
        truncate(&path_str, path_max)
    );

    // same chrome as every dialog; only the title alignment differs, a long
    // path reading better anchored left
    let block = modal_block(&title, theme).title_alignment(Alignment::Left);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let hints = [
        hint("Enter", "open/select"),
        hint("Bksp", "up"),
        hint("j/k", "navigate"),
        hint("Esc", "cancel"),
    ];
    let hint_h = hint_height(&hints, inner.width as usize, theme);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(0),         // entries
            Constraint::Length(1),      // gap above the hints
            Constraint::Length(hint_h), // hints
        ])
        .split(inner);
    let list_rect = rows[0];

    let name_max = usize::from(inner.width.saturating_sub(2)); // 2 cols for the icon
    let items: Vec<ListItem<'_>> = picker
        .entries
        .iter()
        .map(|e| {
            let g = theme.glyphs();
            let (icon, style) = if e.is_dir {
                (
                    format!("{} ", g.arrow_right),
                    Style::default()
                        .fg(theme.dir_col)
                        .add_modifier(Modifier::BOLD),
                )
            } else {
                (format!("{} ", g.note), Style::default().fg(theme.text_dim))
            };
            ListItem::new(Line::from(vec![
                Span::styled(icon, style),
                Span::styled(truncate(&e.name, name_max), style),
            ]))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(picker.cursor));

    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(theme.selection_style())
            .highlight_symbol(""),
        list_rect,
        &mut list_state,
    );

    render_hints(frame, rows[2], &hints, theme);
}
