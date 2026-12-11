//! Settings, in ~/.config/wtmp/config.toml.

use crate::alerts::{Kind, Rules};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::{env, fs, io};

pub const EXAMPLE: &str = r#"# Settings for wtmp. Every line is optional.

# tokyo-night, catppuccin-mocha, catppuccin-latte, gruvbox, nord,
# or terminal to use your terminal's own colours.
# theme = "tokyo-night"

# What to open on: overview, sessions, timeline, boots, users or stats.
# view = "overview"

# How far back to look at first: 24h, 7d, 30d, 90d, 1y or all.
# range = "30d"

# "roomy" or "compact".
# density = "roomy"

# Keep watching for new logins.
# live = true

# Columns in Sessions: user, from, via, tty, started, ended, lasted, id.
# columns = ["user", "from", "via", "tty", "started", "lasted"]

# What to point out under "Worth a look".
# [alerts]
# root_ssh = true
# crash = true
# new_user = true
# new_source = true
# odd_hours = true

# Saved filters, listed in the command palette (Ctrl-P).
# [filters]
# "Remote root" = "user:root is:remote"
"#;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub theme: Option<String>,
    pub view: Option<String>,
    pub range: Option<String>,
    pub density: Option<String>,
    pub live: Option<bool>,
    pub columns: Option<Vec<String>>,
    pub alerts: BTreeMap<String, bool>,
    pub filters: BTreeMap<String, String>,
}

pub fn path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".config")))?;
    Some(base.join("wtmp/config.toml"))
}

pub fn load() -> Result<Config, String> {
    let Some(path) = path() else {
        return Ok(Config::default());
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(Config::default());
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn parse(text: &str) -> Result<Config, String> {
    let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
    let known = |what: &str, v: &str, all: &[&str]| match all.contains(&v) {
        true => Ok(()),
        false => Err(format!("{what} \"{v}\" isn't one of: {}", all.join(", "))),
    };
    if let Some(t) = &c.theme {
        let all: Vec<_> = crate::theme::THEMES.iter().map(|t| t.name).collect();
        known("theme", t, &all)?;
    }
    if let Some(d) = &c.density {
        known("density", d, &["roomy", "compact"])?;
    }
    let kinds = Kind::ALL.map(Kind::key);
    for k in c.alerts.keys() {
        known("alert", k, &kinds)?;
    }
    Ok(c)
}

impl Config {
    pub fn rules(&self) -> Rules {
        let mut r = Rules::default();
        for k in Kind::ALL {
            if let Some(on) = self.alerts.get(k.key()) {
                r.set(k, *on);
            }
        }
        r
    }
}

/// Changes one setting, keeping the rest of the file and its comments.
pub fn save(
    table: Option<&str>,
    key: &str,
    value: impl Into<toml_edit::Value>,
) -> Result<(), String> {
    let path = path().ok_or("no home directory")?;
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => EXAMPLE.to_owned(),
        Err(e) => return Err(e.to_string()),
    };
    let new = edit(&text, table, key, value.into())?;
    let write = || {
        fs::create_dir_all(path.parent().unwrap_or(&path))?;
        // Follow a symlink, so that settings kept in a dotfiles repository stay there.
        let target = fs::canonicalize(&path).unwrap_or(path.clone());
        let tmp = target.with_extension("toml.new");
        fs::write(&tmp, new)?;
        fs::rename(tmp, target)
    };
    write().map_err(|e: io::Error| format!("{}: {e}", path.display()))
}

fn edit(
    text: &str,
    table: Option<&str>,
    key: &str,
    value: toml_edit::Value,
) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    match table {
        None => doc[key] = toml_edit::value(value),
        Some(t) => {
            if !doc.contains_key(t) {
                doc[t] = toml_edit::table();
            }
            doc[t][key] = toml_edit::value(value);
        }
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_is_valid_with_every_line_on() {
        let on: String = EXAMPLE
            .lines()
            .map(|l| {
                l.strip_prefix("# ")
                    .filter(|l| l.contains(" = ") || l.starts_with('['))
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let c = parse(&on).unwrap();
        assert_eq!(c.theme.as_deref(), Some("tokyo-night"));
        assert_eq!(c.alerts.len(), 5);
        assert_eq!(c.filters.len(), 1);
    }

    #[test]
    fn typos_are_errors() {
        for bad in ["theme = \"x\"", "colour = 1", "[alerts]\nodd = true"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn saving_keeps_comments() {
        let text = "# mine\ntheme = \"nord\" # yes\n";
        let new = edit(text, None, "theme", "gruvbox".into()).unwrap();
        assert!(new.starts_with("# mine\ntheme = \"gruvbox\""), "{new}");
        let new = edit(&new, Some("filters"), "My one", "user:a".into()).unwrap();
        let new = edit(&new, None, "range", "7d".into()).unwrap();
        let c = parse(&new).unwrap();
        assert_eq!(c.filters["My one"], "user:a");
        assert_eq!(c.range.as_deref(), Some("7d"));
    }
}
