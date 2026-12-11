//! Keys and the mouse.

use super::Period;
use super::state::{Action, App, Ask, Choice, Hit, Modal, Panel, Sort, View};
use crate::model::Range;
use crate::stats::By;
use crate::theme::THEMES;
use crate::when;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use std::io::{Write, stdout};

impl App {
    pub fn event(&mut self, e: Event) {
        match e {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.key(k),
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(text) => {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                self.type_text(&text);
            }
            _ => {}
        }
    }

    pub fn key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            self.quit = true;
        } else if self.modal.is_some() {
            self.modal_key(k, ctrl);
        } else if self.editing.is_some() {
            self.filter_key(k, ctrl);
        } else {
            self.view_key(k, ctrl);
        }
    }

    fn type_text(&mut self, text: &str) {
        match &mut self.modal {
            Some(Modal::Input { typed, .. }) => typed.push_str(text),
            Some(Modal::Menu {
                typed: Some(typed),
                all,
                shown,
                at,
                ..
            }) => {
                typed.push_str(text);
                (*shown, *at) = (App::search(all, typed), 0);
            }
            None if self.editing.is_some() => {
                let f = format!("{}{text}", self.filter);
                self.set_filter(&f);
            }
            _ => {}
        }
    }

    fn filter_key(&mut self, k: KeyEvent, ctrl: bool) {
        match k.code {
            KeyCode::Enter => {
                self.editing = None;
                if self.filter_error.is_some() {
                    let e = self.filter_error.clone().unwrap_or_default();
                    self.complain(e);
                }
            }
            KeyCode::Esc => {
                let old = self.editing.take().unwrap_or_default();
                self.set_filter(&old);
            }
            KeyCode::Down => self.step(1),
            KeyCode::Up => self.step(-1),
            _ => {
                let mut f = self.filter.clone();
                if edit(&mut f, k, ctrl) {
                    self.set_filter(&f);
                }
            }
        }
    }

    fn modal_key(&mut self, k: KeyEvent, ctrl: bool) {
        let Some(modal) = &mut self.modal else { return };
        match modal {
            Modal::Help { top } => match k.code {
                KeyCode::Down | KeyCode::Char('j') => *top += 1,
                KeyCode::Up | KeyCode::Char('k') => *top = top.saturating_sub(1),
                KeyCode::PageDown => *top += 10,
                KeyCode::PageUp => *top = top.saturating_sub(10),
                _ => self.modal = None,
            },
            Modal::Details => {
                let filter = match k.code {
                    KeyCode::Char('u') => self.selected().map(|s| format!("user:{}", s.user)),
                    KeyCode::Char('f') => self.selected().map(|s| format!("from:{}", s.from())),
                    KeyCode::Char('v') => self.selected().map(|s| format!("via:{}", s.via())),
                    KeyCode::Char('y') => {
                        self.copy();
                        return;
                    }
                    KeyCode::Down | KeyCode::Char('j') => return self.step(1),
                    KeyCode::Up | KeyCode::Char('k') => return self.step(-1),
                    _ => None,
                };
                self.modal = None;
                if let Some(f) = filter {
                    self.show(&f);
                }
            }
            Modal::Input { ask, typed } => match k.code {
                KeyCode::Esc => self.modal = None,
                KeyCode::Enter => {
                    let text = typed.trim().to_owned();
                    if text.is_empty() {
                        return;
                    }
                    let is_name = matches!(ask, Ask::FilterName);
                    self.modal = None;
                    if is_name {
                        self.save_filter(&text);
                    } else {
                        match parse_period(&text) {
                            Some(p) => self.set_period(p),
                            None => self.complain(format!(
                                "\"{text}\" isn't a time; try 14d or 2026-12-01"
                            )),
                        }
                    }
                }
                _ => {
                    edit(typed, k, ctrl);
                }
            },
            Modal::Menu {
                all,
                shown,
                at,
                typed,
                title,
            } => {
                let searching = typed.is_some();
                let mut moved = false;
                match k.code {
                    KeyCode::Esc => {
                        self.modal = None;
                        if let Some(t) = self.old_theme.take() {
                            self.theme = t;
                        }
                        return;
                    }
                    KeyCode::Char('q') if !searching => {
                        return self
                            .modal_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), false);
                    }
                    KeyCode::Enter => return self.choose(None),
                    KeyCode::Char(' ') if *title == "Columns" => return self.choose(None),
                    KeyCode::Down => moved = step(at, 1, shown.len()),
                    KeyCode::Up => moved = step(at, -1, shown.len()),
                    KeyCode::Char('n') if ctrl => moved = step(at, 1, shown.len()),
                    KeyCode::Char('p') if ctrl => moved = step(at, -1, shown.len()),
                    KeyCode::Char('j') if !searching => moved = step(at, 1, shown.len()),
                    KeyCode::Char('k') if !searching => moved = step(at, -1, shown.len()),
                    _ => {
                        if let Some(text) = typed
                            && edit(text, k, ctrl)
                        {
                            (*shown, *at) = (App::search(all, text), 0);
                        }
                    }
                }
                if moved {
                    self.preview();
                }
            }
        }
    }

    /// Shows the highlighted theme straight away.
    fn preview(&mut self) {
        if let Some(Modal::Menu {
            title: "Theme",
            all,
            shown,
            at,
            ..
        }) = &self.modal
            && let Some(Choice {
                action: Action::Theme(i),
                ..
            }) = shown.get(*at).and_then(|i| all.get(*i))
        {
            self.theme = self.level.theme(&THEMES[*i]);
        }
    }

    /// Takes the highlighted choice, or the `n`th.
    fn choose(&mut self, n: Option<usize>) {
        let Some(Modal::Menu { all, shown, at, .. }) = &self.modal else {
            return;
        };
        let at = n.unwrap_or(*at);
        let Some(action) = shown
            .get(at)
            .and_then(|i| all.get(*i))
            .map(|c| c.action.clone())
        else {
            return;
        };
        self.modal = None;
        let column = matches!(action, Action::Column(_));
        self.act(action);
        if column {
            self.columns_menu(at); // stay open to change another
        }
    }

    fn view_key(&mut self, k: KeyEvent, ctrl: bool) {
        use KeyCode::{
            BackTab, Backspace, Char, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right,
            Tab, Up,
        };
        let page = self.page.max(1) as isize;
        if ctrl {
            match k.code {
                Char('p') => self.palette(),
                Char('d') => self.step(page / 2),
                Char('u') => self.step(-page / 2),
                _ => {}
            }
            return;
        }
        match k.code {
            Char('q') => self.quit = true,
            Char('?') => self.act(Action::Help),
            Char(':') => self.palette(),
            Char(c @ '1'..='5') => self.act(Action::Go(View::ALL[c as usize - '1' as usize])),
            Char('/') => self.edit_filter(),
            Char('t') => self.act(Action::Periods),
            Char('T') => self.act(Action::Themes),
            Char('L') => self.act(Action::Live),
            Char('r') => self.act(Action::Reload),
            Char('e') => self.export_menu(),
            Char('b') => self.act(Action::SaveFilter),
            Char('[') | BackTab if self.view != View::Activity || k.code != BackTab => self.turn(4),
            Char(']') | Tab if self.view != View::Activity || k.code != Tab => self.turn(1),
            Tab => self.focus(1),
            BackTab => self.focus(3),
            Esc => {
                if !self.go_back() && !self.filter.is_empty() {
                    self.set_filter("");
                }
            }
            Backspace => {
                if !self.go_back() {
                    self.say("Nothing to go back to");
                }
            }
            Down | Char('j') => self.step(1),
            Up | Char('k') => self.step(-1),
            PageDown => self.step(page),
            PageUp => self.step(-page),
            Home | Char('g') => self.step(isize::MIN / 2),
            End | Char('G') => self.step(isize::MAX / 2),
            Left | Char('h') => self.sideways(-1),
            Right | Char('l') => self.sideways(1),
            Enter => self.open(),
            Char('s') if self.view == View::Sessions => {
                let next = Sort::ALL[(self.sort as usize + 1) % Sort::ALL.len()];
                self.act(Action::Sort(next));
            }
            Char('s') if self.view == View::Activity => self.next_by(1),
            Char('w') if self.view == View::Activity => {
                self.week = !self.week;
                self.pick = None;
                self.panel = Panel::Chart;
            }
            Char('c') if self.view == View::Sessions => self.columns_menu(0),
            Char('y') if self.view == View::Sessions => self.copy(),
            Char('+' | '=') if self.view == View::Timeline => self.zoom(false),
            Char('-') if self.view == View::Timeline => self.zoom(true),
            Char('0') if self.view == View::Timeline => {
                self.window = (self.h.now - when::DAY, self.h.now);
            }
            _ => {}
        }
    }

    fn turn(&mut self, by: usize) {
        self.act(Action::Go(View::ALL[(self.view as usize + by) % 5]));
    }

    fn focus(&mut self, by: usize) {
        self.panel = Panel::ALL[(self.panel as usize + by) % 4];
    }

    fn sideways(&mut self, by: i64) {
        match self.view {
            View::Timeline => self.pan(by),
            View::Activity if self.panel == Panel::Chart => self.move_pick(by as isize, true),
            View::Activity if self.panel == Panel::Ranks => self.next_by(by),
            View::Activity => self.focus(if by > 0 { 1 } else { 3 }),
            _ => {}
        }
    }

    fn next_by(&mut self, by: i64) {
        let i = By::ALL.iter().position(|b| *b == self.by).unwrap_or(0) as i64;
        self.by = By::ALL[(i + by).rem_euclid(By::ALL.len() as i64) as usize];
        self.rows[Panel::Ranks as usize] = 0;
    }

    fn edit_filter(&mut self) {
        if !matches!(self.view, View::Sessions | View::Timeline | View::Activity) {
            self.view = View::Sessions;
        }
        self.editing = Some(self.filter.clone());
    }

    /// Copies through the terminal (OSC 52), which also works over SSH.
    fn copy(&mut self) {
        if let Some(text) = self.copy_text() {
            let _ = write!(stdout(), "\x1b]52;c;{}\x07", base64(text.as_bytes()));
            let _ = stdout().flush();
            self.say("Copied");
        }
    }

    fn mouse(&mut self, m: MouseEvent) {
        let at = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = m.kind == MouseEventKind::ScrollDown;
                if self.modal.is_some() {
                    let code = if down { KeyCode::Down } else { KeyCode::Up };
                    self.modal_key(KeyEvent::new(code, KeyModifiers::NONE), false);
                } else if self.view == View::Timeline && m.modifiers.contains(KeyModifiers::CONTROL)
                {
                    self.zoom(down);
                } else {
                    self.step(if down { 3 } else { -3 });
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if self.modal.is_none() && self.chart.as_ref().is_some_and(|c| c.area.contains(at))
                {
                    self.drag = Some((m.column, m.column));
                    return;
                }
                // The last drawn is on top.
                let hit = self
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(at))
                    .map(|(_, h)| *h);
                self.click(hit);
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let (Some((a, _)), Some(c)) = (self.drag, &self.chart) {
                    let x = m.column.clamp(c.area.x, c.area.right().saturating_sub(1));
                    self.drag = Some((a, x));
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some((a, b)) = self.drag.take() {
                    if a != b {
                        self.select_time(a, b);
                    } else if self.view == View::Activity {
                        // A click: the day under it, or the column.
                        match self.hits.iter().rev().find(|(r, _)| r.contains(at)) {
                            Some((_, h @ (Hit::Time(..) | Hit::Cell(..)))) => self.click(Some(*h)),
                            _ => self.select_time(a, b),
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, hit: Option<Hit>) {
        if self.modal.is_some() {
            match hit {
                Some(Hit::Choice(n)) => self.choose(Some(n)),
                _ => self.modal_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE), false),
            }
            return;
        }
        match hit {
            Some(Hit::Tab(v)) => self.act(Action::Go(v)),
            Some(Hit::Filter) => self.edit_filter(),
            Some(Hit::Period) => self.act(Action::Periods),
            Some(Hit::Panel(p)) => self.panel = p,
            Some(Hit::Time(from, to)) => self.zoom_to(from, to),
            Some(Hit::By(by)) => {
                self.panel = Panel::Ranks;
                self.by = by;
                self.rows[Panel::Ranks as usize] = 0;
            }
            Some(Hit::Cell(r, c)) => {
                (self.panel, self.pick) = (Panel::Chart, Some((r, c)));
                self.open_cell();
            }
            Some(Hit::Row(p, i)) => {
                let again = self.panel == p && self.rows[p as usize] == i;
                (self.panel, self.rows[p as usize]) = (p, i);
                if again {
                    self.open();
                }
            }
            // A click selects; clicking the selected row opens it.
            Some(Hit::List(i)) => {
                let again = *self.cursor() == i;
                *self.cursor() = i;
                if again {
                    self.open();
                }
            }
            Some(Hit::Choice(_)) | None => {}
        }
    }
}

pub fn parse_period(text: &str) -> Option<Period> {
    if text == "all" {
        return Some(Period::Only(Range::ALL));
    }
    match when::parse_span(text) {
        Some(0) => None,
        Some(s) => Some(Period::Last(s)),
        None => Some(Period::Only(Range {
            from: when::parse_last_time(text)?,
            to: i64::MAX,
        })),
    }
}

/// Applies an editing key to a line of text. Returns whether it changed.
fn edit(s: &mut String, k: KeyEvent, ctrl: bool) -> bool {
    match k.code {
        KeyCode::Char('u') if ctrl => s.clear(),
        KeyCode::Char('w') if ctrl => {
            let kept = s.trim_end().rfind(' ').map_or(0, |i| i + 1);
            s.truncate(kept);
        }
        KeyCode::Char('h') if ctrl => {
            s.pop();
        }
        KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => s.push(c),
        KeyCode::Backspace => {
            s.pop();
        }
        _ => return false,
    }
    true
}

/// Moves a selection, wrapping round at the ends.
fn step(at: &mut usize, by: i64, len: usize) -> bool {
    if len > 0 {
        *at = (*at as i64 + by).rem_euclid(len as i64) as usize;
    }
    len > 0
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_standard() {
        for (a, b) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }

    #[test]
    fn typed_periods() {
        assert_eq!(parse_period("14d"), Some(Period::Last(14 * when::DAY)));
        assert_eq!(parse_period("all"), Some(Period::Only(Range::ALL)));
        assert!(parse_period("2026-12-01").is_some());
        assert_eq!(parse_period("soon"), None);
    }
}
