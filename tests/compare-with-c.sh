#!/bin/bash
# Checks that `wtmp last` prints exactly what the C `wtmpdb last` prints.
# The C source comes from git history, so a full clone is needed, along with
# gcc, the SQLite headers, python3 and a built `wtmp`.
#   tests/compare-with-c.sh path/to/wtmp
set -eu
wtmp=$(realpath "$1")
repo=$(realpath "$(dirname "$0")/..")
upstream=2f89826 # wtmpdb 0.81.0, the last commit in C
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/c"
git -C "$repo" archive "$upstream" | tar -x -C "$tmp/c"
repo=$tmp/c

cat > "$tmp/config.h" <<'H'
#define VERSION "0.81.0"
#define PACKAGE "wtmpdb"
#define HAVE_AUDIT 0
#define HAVE_SYSTEMD 0
#define WITH_WTMPDBD 0
H
gcc -w -O1 -D_GNU_SOURCE -D_TIME_BITS=64 -D_FILE_OFFSET_BITS=64 -include stdbool.h \
    -I"$tmp" -I"$repo/include" -I"$repo/lib" -o "$tmp/wtmpdb" \
    "$repo"/src/{wtmpdb,import}.c "$repo"/lib/{libwtmpdb,logwtmpdb,sqlite,mkdir_p}.c -lsqlite3

python3 -I - "$tmp" <<'PY'
import random, sqlite3, sys, time
tmp = sys.argv[1]
T = ("CREATE TABLE wtmp(ID INTEGER PRIMARY KEY, Type INTEGER NOT NULL, User TEXT NOT NULL, "
     "Login INTEGER NOT NULL, Logout INTEGER, TTY TEXT, RemoteHost TEXT, Service TEXT) STRICT;")
S = 10**6
now = int(time.time()) * S
def make(name, rows, **kw):
    db = sqlite3.connect(f"{tmp}/{name}.db")
    if "page" in kw: db.execute(f"PRAGMA page_size={kw['page']}")
    db.execute(T)
    db.executemany("INSERT INTO wtmp(Type,User,Login,Logout,TTY,RemoteHost,Service) VALUES(?,?,?,?,?,?,?)", rows)
    db.commit()
    if "delete" in kw: db.execute(kw["delete"]); db.commit()
    db.close()
def history(seed, n, span, crash=0.15):
    r = random.Random(seed); rows = []; t = now - span * 86400 * S
    for b in range(n):
        boot = t; end = boot + int(r.uniform(60, span*86400/n) * S)
        if b == n-1: end = now
        crashed = r.random() < crash
        kind = "soft-reboot" if r.random() < .2 else "reboot"
        rows.append((1, kind, boot, None if crashed or b == n-1 else end, "~", "6.1.0-%d" % b, None))
        for i in range(r.randint(0, 12)):
            s = boot + int(r.random() * (end-boot)); e = s + int(r.random()**3 * (end-s))
            open_ = r.random() < .2
            rows.append((3, r.choice(["arun", "root", "averyveryverylongusername", "bob"]), s,
              None if open_ else e, r.choice(["tty1", "pts/0", "pts/123456789012345", ":0", None]),
              r.choice([None, "", ":0", "10.0.0.7", "2001:db8::1:2:3:4:5", "a-very-long-host.example.com", "127.0.0.1", 'q"uo\\te']),
              r.choice([None, "sshd", "gdm-password", "login"])))
        t = end + int(r.uniform(5, 4000) * S)
    r.shuffle(rows); return rows
make("normal", history(1, 10, 40)); make("long", history(2, 60, 900)); make("crashy", history(3, 25, 100, .9))
make("big", history(4, 1500, 1000), page=512); make("deleted", history(5, 300, 300), delete="DELETE FROM wtmp WHERE ID%3=0")
make("wide", [(3, "u"*9000, now-S*60, None, "pts/1", "h"*70000, "s"*500)]+history(6, 3, 5), page=65536)
make("empty", []); make("alldeleted", history(7, 20, 20), delete="DELETE FROM wtmp")
make("odd", [(0,"e",now-9*S,None,"t",None,None),(2,"r",now-8*S,now-9*S,"t",None,None),(7,"x",now-7*S,None,None,None,None),
             (3,"a",0,0,"t",None,None),(1,"reboot",now-99*S,None,"~","k",None),(3,"neg",now,now-400*86400*S,"t","h",None)])
open(f"{tmp}/zero.db", "w")
PY

d=$(date -d '-10 days' '+%Y-%m-%d'); dt=$(date -d '-20 days' '+%Y-%m-%d %H:%M')
cases=("" "-a" "-F" "-R" "-S" "-w" "-x" "-j" "-5" "-n 3" "-n5" "-12 -x" "-aw" "-xFw" "-jx" "-jR" "-jS" "-jF" "-Sa" "-SR" "-SwxF"
  "--time-format=iso" "--time-format notime" "--time-format short" "-j --time-format=notime" "-j --time-format=iso" "-jx --time-format=full"
  "-s yesterday" "-s today" "-t $d" "-s $d" "-x -s $d" "-x -t $d" "-x -s $d -t today" "-p $d" "-p now" "-x -p $d" "-s 03:00" "-t now"
  "arun" "root pts/0" "-x arun reboot" "bob -F" "-- arun" "nobody" "--sinc=$d" "--full" "--fullt" "-q" "-s bogus" "--time-format x" "-aR" "-di" "-n"
  "-n x" "extra --json" "--limit=2 -x" "-s 2026-13-40")
fail=0 n=0
for tz in UTC Asia/Kolkata America/New_York Australia/Lord_Howe; do
  for db in "$tmp"/*.db; do
    for c in "${cases[@]}" ; do
      for extra in "" "-s|$dt"; do
        IFS=' ' read -ra args <<< "$c"
        [ -n "$extra" ] && args+=(-s "$dt")
        n=$((n+1))
        a=$(TZ=$tz "$tmp/wtmpdb" last -f "$db" "${args[@]}" 2>/dev/null; echo "exit $?")
        b=$(TZ=$tz "$wtmp" last -f "$db" "${args[@]}" 2>/dev/null; echo "exit $?")
        if [ "$a" != "$b" ]; then
          # Known and intended: the C version's JSON is invalid when there are no entries.
          if [[ $b == *'"entries": ['* && $a != *'   ]'* ]]; then continue; fi
          fail=$((fail+1))
          if [ $fail -le 8 ]; then
            echo "DIFFERS: TZ=$tz $(basename "$db") ${args[*]}"
            diff <(echo "$a") <(echo "$b") | cut -c1-150 | head -6 || true
          fi
        fi
      done
    done
  done
done
# Name lookups are slow, so only once.
for c in -d -i; do
  n=$((n+1))
  if ! diff <("$tmp/wtmpdb" last -f "$tmp/normal.db" $c) <("$wtmp" last -f "$tmp/normal.db" $c); then
    fail=$((fail+1))
  fi
done
echo "$n comparisons, $fail differences"
[ $fail = 0 ]
