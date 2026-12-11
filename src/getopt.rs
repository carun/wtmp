//! Enough of getopt_long for `last`: clustered short options, `-n5`, `--since=X`,
//! unambiguous long prefixes, and options after operands.

pub struct Spec {
    pub long: &'static str,
    pub short: char,
    pub arg: bool,
}

pub const fn opt(long: &'static str, short: char, arg: bool) -> Spec {
    Spec { long, short, arg }
}

pub type Parsed = (Vec<(char, String)>, Vec<String>);

/// Digits are accepted as options when `digits` is set (`last -10`).
pub fn parse(args: &[String], specs: &[Spec], digits: bool) -> Result<Parsed, String> {
    let (mut opts, mut operands) = (Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            operands.extend(it.by_ref().cloned());
        } else if let Some(long) = a.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_owned())),
                None => (long, None),
            };
            let mut hits: Vec<_> = specs.iter().filter(|s| s.long.starts_with(name)).collect();
            if let Some(exact) = specs.iter().find(|s| s.long == name) {
                hits = vec![exact];
            }
            let spec = match hits.as_slice() {
                [s] => *s,
                [] => return Err(format!("unrecognized option '--{name}'")),
                _ => return Err(format!("option '--{name}' is ambiguous")),
            };
            let value = match (spec.arg, value) {
                (true, Some(v)) => v,
                (true, None) => it
                    .next()
                    .cloned()
                    .ok_or_else(|| format!("option '--{}' requires an argument", spec.long))?,
                (false, None) => String::new(),
                (false, Some(_)) => {
                    return Err(format!(
                        "option '--{}' doesn't allow an argument",
                        spec.long
                    ));
                }
            };
            opts.push((spec.short, value));
        } else if a.len() > 1 && a.starts_with('-') {
            let mut rest = a[1..].chars();
            while let Some(c) = rest.next() {
                if digits && c.is_ascii_digit() {
                    opts.push((c, String::new()));
                    continue;
                }
                let Some(spec) = specs.iter().find(|s| s.short == c) else {
                    return Err(format!("invalid option -- '{c}'"));
                };
                if !spec.arg {
                    opts.push((c, String::new()));
                    continue;
                }
                let value = match rest.as_str() {
                    "" => it
                        .next()
                        .cloned()
                        .ok_or_else(|| format!("option requires an argument -- '{c}'"))?,
                    v => v.to_owned(),
                };
                opts.push((c, value));
                break;
            }
        } else {
            operands.push(a.clone());
        }
    }
    Ok((opts, operands))
}
