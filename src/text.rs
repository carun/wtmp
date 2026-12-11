//! Making untrusted text safe to show. User and host names come from whoever
//! tried to connect, so they can contain terminal escape sequences.

/// Replaces control characters, bidirectional overrides and other invisible
/// characters that could rewrite or disguise what's on screen.
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            c if c.is_control() => '?',
            '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2069}'
            | '\u{feff}' => '?',
            c => c,
        })
        .collect()
}

pub fn html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A CSV field. A leading =, +, - or @ would be run as a formula by spreadsheets.
pub fn csv(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

pub fn markdown(s: &str) -> String {
    html(s).replace('|', "\\|").replace('`', "\\`")
}

/// Cuts to `max` characters, ending in "…" if anything was lost.
pub fn fit(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    if max > 0 {
        out.push('…');
    }
    out
}

/// Cuts to at most `max` bytes without splitting a character, as C's `%.*s` would.
pub fn fit_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    s[..s.floor_char_boundary(max)].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_cannot_reach_the_terminal() {
        assert_eq!(clean("a\x1b[2Jb\u{9b}c\u{202e}d"), "a?[2Jb?c?d");
    }

    #[test]
    fn formulas_are_defused() {
        assert_eq!(csv("=1+1"), "'=1+1");
        assert_eq!(csv("a,\"b"), "\"a,\"\"b\"");
    }
}
