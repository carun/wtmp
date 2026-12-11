# wtmp

Who logged in to this Linux machine, when, and from where. `wtmp` reads the login
database kept by [wtmpdb](https://github.com/thkukuk/wtmpdb) and shows it as a dashboard,
as short reports, or as the classic `last`.

![The wtmp dashboard: a calendar of logins, a day's hours, rankings, sessions, timeline and boots](docs/demo.gif)

The Activity view draws the period to fit its length: hours for a day, days by hour for a
week, a calendar for longer, and months for years. Enter or a click opens a day, month or hour,
and Esc goes back.

It's written in pure Rust, with no C libraries. It never writes to the database file.

## Install

You need a system that already records logins with wtmpdb: this program reads those
records, but doesn't make them.

Static binaries for x86_64 and arm64, which run on any distribution, are on the
[releases page](https://github.com/carun/wtmp/releases). Or, with Rust 1.91 or later:

```
cargo install wtmp
```

## Use

| Command | What it does |
|---|---|
| `wtmp` | Dashboard, or a summary if the output isn't a terminal |
| `wtmp summary` | An overview in a few lines |
| `wtmp sessions` | List logins |
| `wtmp who` | Who is logged in now |
| `wtmp boots` | When the machine started and stopped |
| `wtmp timeline` | Logins drawn against time |
| `wtmp user NAME` | Everything about one user |
| `wtmp stats --by host` | Count by user, host, service, hour, weekday or kernel |
| `wtmp alerts` | Things worth a second look; exits with 1 if there are any |
| `wtmp watch --notify` | Show logins and logouts as they happen |
| `wtmp report --html FILE` | One self-contained web page |
| `wtmp last` | Exactly what `wtmpdb last` prints, with the same options |

Reports take `--since 7d`, `--until`, `--user`, `--host`, `--service`, `--where FILTER`, and
`--format table|json|csv|markdown`. In the dashboard, press `?` for help and `Ctrl-P` for
every command.

### Filters

`user:arun from:10.0.* via:sshd longer:1h -tty:pts/1 is:active on:mon hour:9-17`

Terms combine. `*` matches anything, commas give choices, a leading `-` excludes, and any
other word matches loosely.

### Settings

`wtmp config` creates `~/.config/wtmp/config.toml`, with every setting explained. Themes are
`tokyo-night`, `catppuccin-mocha`, `catppuccin-latte`, `gruvbox`, `nord` and `terminal`.

## How to read the numbers

- **Crashed** means the machine went down without recording a shutdown. The session's end is
  unknown, so it isn't in any total, and uptime is shown as "at least".
- **Time logged in** counts simultaneous sessions once.
- **Alerts** are hints from simple rules, not intrusion detection.
- **Failed logins** aren't shown, because wtmpdb doesn't record them.

## Changing the database

`wtmp boot`, `shutdown`, `rotate` and `import` work only through the `wtmpdbd` service, and
only as root. Some distributions, such as Ubuntu, ship wtmpdb without that service; there, use
the original `wtmpdb` for those. `WTMP_SOCKET` points `wtmp` at another `wtmpdbd`, for testing. Unlike the original, `wtmp boot` doesn't send a record
to the audit log.

If a write to the database was interrupted, or it has unmerged changes in a `-wal` file, `wtmp`
says so rather than show wrong data.

## Development

```
cargo test                                          # some tests need sqlite3
UPDATE_SCREENS=1 cargo test                         # accept changes to the dashboard
tests/compare-with-c.sh target/release/wtmp         # compare `last` with the C original
tests/with-c-daemon.sh target/release/wtmp          # every command, against the C wtmpdbd
tests/demo-db.py demo.db && cargo run -- -f demo.db # try it on invented logins
tests/record-demo.py demo.db docs/demo.gif           # re-record the animation above
```

## Credits

Began as a rewrite of [wtmpdb](https://github.com/thkukuk/wtmpdb) by Thorsten Kukuk and others.
BSD 2-Clause licence.
