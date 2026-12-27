//! The page's screen, as something ratatui can draw on.

use ratatui::{
    backend::{Backend, ClearType, WindowSize},
    buffer::Cell,
    layout::{Position, Size},
    style::{Color, Modifier},
};
use std::convert::Infallible;
use unicode_width::UnicodeWidthStr;

use super::Host;

/// The sixteen console colours as VGA has them, to find the nearest one to a
/// theme's.
const CONSOLE: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (170, 0, 0),
    (0, 170, 0),
    (170, 85, 0),
    (0, 0, 170),
    (170, 0, 170),
    (0, 170, 170),
    (170, 170, 170),
    (85, 85, 85),
    (255, 85, 85),
    (85, 255, 85),
    (255, 255, 85),
    (85, 85, 255),
    (255, 85, 255),
    (85, 255, 255),
    (255, 255, 255),
];

/// What a console draws in when nobody says.
const FG: u8 = 7;
const BG: u8 = 0;

/// The first of the bright eight. A console shows bold as the bright version
/// of a colour, having no bold face.
const BRIGHT: u8 = 8;

/// A [`Host`] as a ratatui backend.
pub struct Screen<H> {
    pub host: H,
}

impl<H> Screen<H> {
    pub const fn new(host: H) -> Self {
        Self { host }
    }
}

impl<H: Host> Backend for Screen<H> {
    type Error = Infallible;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        for (x, y, cell) in content {
            let (fg, bg) = colours(cell);
            // one character to a cell, so an accent drawn as a second one goes
            let ch = cell.symbol().chars().next().unwrap_or(' ');
            // a wide one covers the next cell too, which ratatui leaves out: a
            // terminal blanks it by itself. Blanked first, in case the page
            // draws the character across both.
            if cell.symbol().width() > 1 {
                self.host.put(x + 1, y, ' ', fg, bg);
            }
            self.host.put(x, y, ch, fg, bg);
        }
        Ok(())
    }

    // audium draws its own cursors
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        Ok(Position::ORIGIN)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, _position: P) -> Result<(), Self::Error> {
        Ok(())
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        let (columns, rows) = self.host.size();
        for y in 0..rows {
            for x in 0..columns {
                self.host.put(x, y, ' ', FG, BG);
            }
        }
        Ok(())
    }

    /// All of it, whatever was asked: the next frame draws every cell anyway.
    fn clear_region(&mut self, _region: ClearType) -> Result<(), Self::Error> {
        self.clear()
    }

    fn size(&self) -> Result<Size, Self::Error> {
        let (width, height) = self.host.size();
        Ok(Size { width, height })
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        Ok(WindowSize {
            columns_rows: self.size()?,
            pixels: Size::ZERO,
        })
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// A cell's two colours, with the styles a console shows as colour applied.
fn colours(cell: &Cell) -> (u8, u8) {
    let mut fg = console(cell.fg).unwrap_or(FG);
    let mut bg = console(cell.bg).unwrap_or(BG);
    if cell.modifier.contains(Modifier::REVERSED) {
        std::mem::swap(&mut fg, &mut bg);
    }
    // black stays: bright black is grey, and black is drawn on a light ground
    if cell.modifier.contains(Modifier::BOLD) && fg != BG && fg < BRIGHT {
        fg += BRIGHT;
    }
    (fg, bg)
}

/// The console's number for a colour, or `None` for whatever is the default.
fn console(colour: Color) -> Option<u8> {
    Some(match colour {
        Color::Reset => return None,
        Color::Black => 0,
        Color::Red => 1,
        Color::Green => 2,
        Color::Yellow => 3,
        Color::Blue => 4,
        Color::Magenta => 5,
        Color::Cyan => 6,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 9,
        Color::LightGreen => 10,
        Color::LightYellow => 11,
        Color::LightBlue => 12,
        Color::LightMagenta => 13,
        Color::LightCyan => 14,
        Color::White => 15,
        // audium's themes use none past the sixteen
        Color::Indexed(index) => index % 16,
        Color::Rgb(r, g, b) => nearest(r, g, b),
    })
}

fn nearest(r: u8, g: u8, b: u8) -> u8 {
    let apart = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
    (0_u8..)
        .zip(CONSOLE)
        .min_by_key(|(_, (cr, cg, cb))| apart(r, *cr) + apart(g, *cg) + apart(b, *cb))
        .map_or(FG, |(index, _)| index)
}
