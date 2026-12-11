# wtmp

Who logged in to this Linux machine, when, and from where. `wtmp` reads the login
database kept by [wtmpdb](https://github.com/thkukuk/wtmpdb) and shows it as a dashboard,
as short reports, or as the classic `last`.

```
 wtmp  1 Overview  2 Sessions  3 Timeline  4 Boots  5 Users  6 Stats ● LIVE 30d
 ──────────────────────────────────────────────────────────────────────────────

  115 sessions       2 active now       96.6% up           4 boots
  ▲ 8%               ● ●                ━━━━━━━━━━━╌       = no change

  Now
  ● deploy     pts/1    10.0.4.17           sshd                  13m
  ● arun       tty2     local               gdm-password       3h 05m

▸ Monday 13:00, 5 logins          Who
       00    06    12    18       arun           ██████████████████████   104
  Mon  ·······▒·░▒▒▒█░▒░·▒····░   deploy         █▌                         7
  Tue  ·▒·····░░▒░▒▒▒·░░▒░·····   kavya          ▍                          2
  Wed  ······░░░█▒█·█░··▒░░·░··
  Thu  ··░·░···▒··▒▒░·▒░·░░····   How
  Fri  ··░··░░·░▒░░▒░▒▒▒··▒░···   gdm-password   ██████████████████████    55
  Sat  ···░········▒░·░░·······   sshd           ████████████████████▍     51
  Sun  ··········░····░········   login          ███▋                       9
```

It's written in pure Rust, with no C libraries. It never writes to the database file.

## Install

You need Rust 1.91 or later, and a system that already records logins with wtmpdb: this
program reads those records, but doesn't make them.

```
cargo install --path .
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

`wtmp boot`, `shutdown`, `rotate` and `import` work only through the `wtmpdbd` service. Without
it, use the original `wtmpdb` for those. Unlike the original, `wtmp boot` doesn't send a record
to the audit log.

If a write to the database was interrupted, or it has unmerged changes in a `-wal` file, `wtmp`
says so rather than show wrong data.

## Development

```
cargo test                                          # some tests need sqlite3
UPDATE_SCREENS=1 cargo test                         # accept changes to the dashboard
tests/compare-with-c.sh target/release/wtmp         # compare `last` with the C original
tests/demo-db.py demo.db && cargo run -- -f demo.db # try it on invented logins
```

## Credits

Began as a rewrite of [wtmpdb](https://github.com/thkukuk/wtmpdb) by Thorsten Kukuk and others.
BSD 2-Clause licence.
