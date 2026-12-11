# wtmp

Who logged in to this Linux machine, when, and from where. `wtmp` reads the login
database kept by [wtmpdb](https://github.com/thkukuk/wtmpdb) and shows it as a dashboard,
as short reports, or as the classic `last`.

```
 wtmp  1 Activity  2 Sessions  3 Timeline  4 Boots  5 Users          ● LIVE 30d
 ──────────────────────────────────────────────────────────────────────────────
  / type / to filter: user:name  from:10.*  is:active  longer:1h     103 of 103

  103 sessions       2 active now       at least 96.1% up  6 boots, 1 crash
  ▼ 12%              ● ●                ━━━━━━━━━━━╌       ▲ 100%

  Now 1/2       ● deploy     pts/1    10.0.4.17           sshd
  Worth a look  ! Crash: the boot of 3 Dec 20:31 has no shutdown record
▸ Logins each day: Fri 11 Dec 2026, 4 logins                    less ■■■■■ more
       Nov 2026       Dec
  Mon         16   23   30    7
  Tue         17   24    1    8
  Wed    11   18   25    2    9
  Thu    12   19   26    3   10
  Fri    13   20   27    4   11
  Sat    14   21   28    5
  Sun    15   22   29    6

  How long sessions last             By user source service hour weekday kernel
  under 1m     0  1-4h     █  38     arun       ███████████    89  ▼ 18%
  1-5m     ▂   5  4-12h    ▃  10     deploy     █▎             10  ▲ 67%
  5-15m    ▄  14  over 12h ▂   2     mani       ▎               2  = no change
  15-60m   ▇  32                     kavya      ▏               1  = no change
```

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
```

## Credits

Began as a rewrite of [wtmpdb](https://github.com/thkukuk/wtmpdb) by Thorsten Kukuk and others.
BSD 2-Clause licence.
