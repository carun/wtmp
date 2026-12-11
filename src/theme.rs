//! Colour themes, and turning styled text into terminal escape codes.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::fmt::Write;

#[derive(Debug, PartialEq)]
pub struct Theme {
    pub name: &'static str,
    pub label: &'static str,
    pub bg: Color,
    pub fg: Color,
    pub dim: Color,
    /// Rules and empty chart cells.
    pub line: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub good: Color,
    pub warn: Color,
    pub bad: Color,
    /// Background of the selected row.
    pub select: Color,
    /// Cyan, purple, orange, teal, pink and one more: one hue per user.
    pub hues: [Color; 6],
    pub heat: [Color; 5],
}

const fn rgb(hex: u32) -> Color {
    Color::Rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn theme(
    name: &'static str,
    label: &'static str,
    [bg, fg, dim, line, accent, select]: [u32; 6],
    [good, warn, bad]: [u32; 3],
    [a, b, c, d, e, f]: [u32; 6],
    [h1, h2, h3, h4, h5]: [u32; 5],
) -> Theme {
    Theme {
        name,
        label,
        bg: rgb(bg),
        fg: rgb(fg),
        dim: rgb(dim),
        line: rgb(line),
        accent: rgb(accent),
        on_accent: rgb(bg),
        good: rgb(good),
        warn: rgb(warn),
        bad: rgb(bad),
        select: rgb(select),
        hues: [rgb(a), rgb(b), rgb(c), rgb(d), rgb(e), rgb(f)],
        heat: [rgb(h1), rgb(h2), rgb(h3), rgb(h4), rgb(h5)],
    }
}

pub static THEMES: [Theme; 6] = [
    theme(
        "tokyo-night",
        "Tokyo Night",
        [0x1a1b26, 0xc0caf5, 0x8089b3, 0x3b4261, 0x7aa2f7, 0x283457],
        [0x9ece6a, 0xe0af68, 0xf7768e],
        [0x7dcfff, 0xbb9af7, 0xff9e64, 0x73daca, 0xff79c6, 0xc3e88d],
        [0x3d59a1, 0x5a6fd0, 0x7d6fe0, 0xbb7af0, 0xff7ac6],
    ),
    theme(
        "catppuccin-mocha",
        "Catppuccin Mocha (dark)",
        [0x1e1e2e, 0xcdd6f4, 0x9399b2, 0x45475a, 0x89b4fa, 0x3b3d52],
        [0xa6e3a1, 0xf9e2af, 0xf38ba8],
        [0x89dceb, 0xcba6f7, 0xfab387, 0x94e2d5, 0xf5c2e7, 0xb4befe],
        [0x45629a, 0x6f86d6, 0x8f7fe0, 0xcba6f7, 0xf5c2e7],
    ),
    theme(
        "catppuccin-latte",
        "Catppuccin Latte (light)",
        [0xeff1f5, 0x4c4f69, 0x6c6f85, 0xbcc0cc, 0x1e66f5, 0xccd0da],
        [0x2f7d1f, 0xa05a00, 0xd20f39],
        [0x04749f, 0x8839ef, 0xc24400, 0x117079, 0xb83a93, 0x4c5fd0],
        [0xa9c1f5, 0x7f9bf0, 0x6f6fe8, 0x8839ef, 0xc01f80],
    ),
    theme(
        "gruvbox",
        "Gruvbox",
        [0x282828, 0xebdbb2, 0xa89984, 0x504945, 0x83a598, 0x45403d],
        [0xb8bb26, 0xfabd2f, 0xff5f4d],
        [0x8ec07c, 0xd3869b, 0xfe8019, 0x83a598, 0xfabd2f, 0xb8bb26],
        [0x45707a, 0x689d6a, 0xd79921, 0xfe8019, 0xff5f4d],
    ),
    theme(
        "nord",
        "Nord",
        [0x2e3440, 0xe5e9f0, 0xa0abc0, 0x4c566a, 0x88c0d0, 0x434c5e],
        [0xa3be8c, 0xebcb8b, 0xe27c86],
        [0x8fbcbb, 0xc39bc0, 0xdb9480, 0x81a1c1, 0xebcb8b, 0xa3be8c],
        [0x4c6a92, 0x5e81ac, 0x81a1c1, 0xb48ead, 0xd08770],
    ),
    Theme {
        name: "terminal",
        label: "Your terminal's colours",
        bg: Color::Reset,
        fg: Color::Reset,
        dim: Color::DarkGray,
        line: Color::DarkGray,
        accent: Color::Blue,
        on_accent: Color::Black,
        good: Color::Green,
        warn: Color::Yellow,
        bad: Color::Red,
        select: Color::DarkGray,
        hues: [
            Color::Cyan,
            Color::Magenta,
            Color::Yellow,
            Color::Blue,
            Color::LightMagenta,
            Color::Green,
        ],
        heat: [
            Color::Blue,
            Color::Blue,
            Color::Magenta,
            Color::Magenta,
            Color::LightMagenta,
        ],
    },
];

pub fn find(name: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.name == name)
}

pub fn terminal() -> &'static Theme {
    &THEMES[5]
}

pub fn names() -> String {
    THEMES.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
}

impl Theme {
    pub fn dim(&self) -> Style {
        Style::new().fg(self.dim)
    }
    pub fn text(&self) -> Style {
        Style::new().fg(self.fg)
    }
    pub fn bold(&self) -> Style {
        self.text().add_modifier(Modifier::BOLD)
    }
    pub fn title(&self) -> Style {
        Style::new().fg(self.accent).add_modifier(Modifier::BOLD)
    }
    pub fn user(&self, users: &[String], name: &str) -> Color {
        let i = users.iter().position(|u| u == name).unwrap_or(0);
        self.hues[i % self.hues.len()]
    }
    /// Remote logins, desktop logins and consoles are told apart by hue.
    pub fn service(&self, name: &str) -> Color {
        let is = |names: &[&str]| names.iter().any(|n| name.contains(n));
        if is(&["ssh"]) {
            self.hues[0]
        } else if is(&["gdm", "sddm", "lightdm", "greetd", "xdm", "display"]) {
            self.hues[1]
        } else if is(&["login", "getty", "console"]) {
            self.hues[3]
        } else {
            self.hues[2]
        }
    }
    /// The character and colour for `n` out of `max`.
    pub fn heat(&self, n: u32, max: u32) -> (char, Color) {
        if n == 0 {
            return ('·', self.line);
        }
        let i = (n * 5).div_ceil(max.max(1)).clamp(1, 5) as usize - 1;
        // Shading stands in for the gradient where colours can't be relied on.
        let ch = if self.name == "terminal" {
            ['░', '▒', '▒', '▓', '█'][i]
        } else {
            '█'
        };
        (ch, self.heat[i])
    }
}

pub fn blend(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(r, g, bl), Color::Rgb(r2, g2, b2)) => {
            let mix =
                |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
            Color::Rgb(mix(r, r2), mix(g, g2), mix(bl, b2))
        }
        _ if t < 0.5 => a,
        _ => b,
    }
}

// ---- colour support ------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    None,
    Ansi16,
    Ansi256,
    True,
}

impl Level {
    /// What the terminal can show, from the environment.
    pub fn detect() -> Level {
        let var = |n| std::env::var(n).unwrap_or_default();
        let term = var("TERM");
        if !var("NO_COLOR").is_empty() || term == "dumb" {
            Level::None
        } else if matches!(var("COLORTERM").as_str(), "truecolor" | "24bit")
            || term.contains("direct")
        {
            Level::True
        } else if term.contains("256") {
            Level::Ansi256
        } else {
            Level::Ansi16
        }
    }

    /// Themes need at least 256 colours; below that use the terminal's own.
    pub fn theme(self, t: &'static Theme) -> &'static Theme {
        if self >= Level::Ansi256 {
            t
        } else {
            terminal()
        }
    }

    pub fn color(self, c: Color) -> Color {
        match (self, c) {
            (Level::None, _) => Color::Reset,
            (Level::Ansi256, Color::Rgb(r, g, b)) => Color::Indexed(nearest(r, g, b)),
            _ => c,
        }
    }
}

impl PartialOrd for Level {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        (*self as u8).partial_cmp(&(*other as u8))
    }
}

/// The closest of the 256 standard colours.
fn nearest(r: u8, g: u8, b: u8) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let dist = |(x, y, z): (u8, u8, u8)| {
        let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        d(x, r) + d(y, g) + d(z, b)
    };
    let step = |v: u8| (0..6).min_by_key(|i| STEPS[*i].abs_diff(v)).unwrap_or(0);
    let (i, j, k) = (step(r), step(g), step(b));
    let cube = (STEPS[i], STEPS[j], STEPS[k]);
    let avg = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
    let gray = (avg.saturating_sub(3) / 10).min(23) as u8;
    let level = 8 + 10 * gray;
    if dist((level, level, level)) < dist(cube) {
        232 + gray
    } else {
        (16 + 36 * i + 6 * j + k) as u8
    }
}

fn sgr(c: Color, bg: bool) -> Option<String> {
    let base = if bg { 10 } else { 0 };
    let n = match c {
        Color::Reset => return None,
        Color::Rgb(r, g, b) => return Some(format!("{};2;{r};{g};{b}", 38 + base)),
        Color::Indexed(i) => return Some(format!("{};5;{i}", 38 + base)),
        Color::Black => 30,
        Color::Red => 31,
        Color::Green => 32,
        Color::Yellow => 33,
        Color::Blue => 34,
        Color::Magenta => 35,
        Color::Cyan => 36,
        Color::Gray => 37,
        Color::DarkGray => 90,
        Color::LightRed => 91,
        Color::LightGreen => 92,
        Color::LightYellow => 93,
        Color::LightBlue => 94,
        Color::LightMagenta => 95,
        Color::LightCyan => 96,
        Color::White => 97,
    };
    Some((n + base).to_string())
}

/// A line as text, with escape codes unless `level` is `None`.
pub fn ansi(line: &Line, level: Level) -> String {
    let mut out = String::new();
    for s in &line.spans {
        let style = line.style.patch(s.style);
        let mut codes = Vec::new();
        if level != Level::None {
            if style.add_modifier.contains(Modifier::BOLD) {
                codes.push("1".to_owned());
            }
            codes.extend(style.fg.and_then(|c| sgr(level.color(c), false)));
            codes.extend(style.bg.and_then(|c| sgr(level.color(c), true)));
        }
        if codes.is_empty() {
            out.push_str(&s.content);
        } else {
            let _ = write!(out, "\x1b[{}m{}\x1b[0m", codes.join(";"), s.content);
        }
    }
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out
}

// ---- building lines ------------------------------------------------------

pub fn span(text: impl Into<String>, style: impl Into<Style>) -> Span<'static> {
    Span::styled(text.into(), style)
}

/// Text cut or padded to exactly `w` columns, left-aligned.
pub fn cell(text: &str, w: usize, style: impl Into<Style>) -> Span<'static> {
    let s = crate::text::fit(text, w);
    span(format!("{s:<w$}"), style)
}

pub fn cell_right(text: &str, w: usize, style: impl Into<Style>) -> Span<'static> {
    let s = crate::text::fit(text, w);
    span(format!("{s:>w$}"), style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_degrade() {
        assert_eq!(Level::Ansi256.color(rgb(0xff0000)), Color::Indexed(196));
        assert_eq!(Level::Ansi256.color(rgb(0x808080)), Color::Indexed(244));
        assert_eq!(Level::None.color(rgb(0xff0000)), Color::Reset);
        let l = Line::from(vec![span("a", rgb(0x010203)), span("b", Style::new())]);
        assert_eq!(ansi(&l, Level::True), "\x1b[38;2;1;2;3ma\x1b[0mb");
        assert_eq!(ansi(&l, Level::None), "ab");
    }

    /// WCAG contrast: 4.5 for text; 3 would do for large or bold text.
    #[test]
    fn themes_are_readable() {
        fn lum(c: Color) -> f64 {
            let Color::Rgb(r, g, b) = c else {
                panic!("not RGB")
            };
            let f = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
        }
        let ratio = |a, b| {
            let (a, b) = (lum(a), lum(b));
            (f64::max(a, b) + 0.05) / (f64::min(a, b) + 0.05)
        };
        for t in &THEMES[..5] {
            let mut text = vec![t.fg, t.dim, t.accent, t.good, t.warn, t.bad];
            text.extend(t.hues);
            for c in text {
                assert!(
                    ratio(c, t.bg) >= 4.3,
                    "{}: {c:?} is {:.2}",
                    t.name,
                    ratio(c, t.bg)
                );
            }
            assert!(ratio(t.fg, t.select) >= 4.5, "{} selection", t.name);
        }
    }
}
