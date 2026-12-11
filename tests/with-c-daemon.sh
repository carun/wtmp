#!/bin/bash
# Runs wtmp against the real C wtmpdbd, built from git history, on a database
# of invented logins in a temporary directory. The system's own records and
# daemon are never touched.
#
# The daemon is changed in two ways only: its database and socket live in
# the temporary directory, and it accepts changes from the user running
# this script as well as from root.
#
# Needs a full clone, gcc, python3, sqlite3, and the SQLite and libsystemd
# (257 or later, for sd-varlink) headers.
#   tests/with-c-daemon.sh path/to/wtmp
set -eu
wtmp=$(realpath "$1")
repo=$(realpath "$(dirname "$0")/..")
upstream=2f89826 # wtmpdb 0.81.0, the last commit in C
tmp=$(mktemp -d)
pid=
trap '[ -n "$pid" ] && kill "$pid" 2>/dev/null; rm -rf "$tmp"' EXIT

mkdir "$tmp/c" "$tmp/run"
git -C "$repo" archive "$upstream" | tar -x -C "$tmp/c"
c=$tmp/c
sed -i "s|\"/var/lib/wtmpdb/wtmp.db\"|\"$tmp/wtmp.db\"|; s|\"/run/wtmpdb\"|\"$tmp/run\"|" "$c/include/wtmpdb.h"
sed -i "s/if (peer_uid != 0)/if (peer_uid != 0 \&\& peer_uid != $(id -u))/" "$c/src/wtmpdbd.c"
cat > "$tmp/config.h" <<'H'
#define VERSION "0.81.0"
#define PACKAGE "wtmpdb"
#define HAVE_AUDIT 0
#define HAVE_SYSTEMD 1
#define WITH_WTMPDBD 1
H
build() {
  gcc -w -O1 -D_GNU_SOURCE -D_TIME_BITS=64 -D_FILE_OFFSET_BITS=64 -include stdbool.h \
      -I"$tmp" -I"$c/include" -I"$c/lib" -o "$tmp/$1" "${@:2}" \
      "$c"/lib/{libwtmpdb,logwtmpdb,sqlite,mkdir_p,varlink}.c -lsqlite3 -lsystemd
}
build wtmpdbd "$c/src/wtmpdbd.c" "$c/src/varlink-org.openSUSE.wtmpdb.c"
build wtmpdb "$c/src/wtmpdb.c" "$c/src/import.c"

python3 -I "$repo/tests/demo-db.py" "$tmp/wtmp.db"
# An old-style wtmp file to import: a boot, one session and a shutdown.
python3 -I - "$tmp/old-wtmp" <<'PY'
import struct, sys, time
t0 = int(time.time()) - 400 * 86400
def rec(kind, pid, line, user, host, t):
    b = bytearray(384)
    struct.pack_into("<hxxi", b, 0, kind, pid)
    b[8:8 + len(line)] = line.encode()
    if line == "~": b[40:43] = b"~~\0"
    b[44:44 + len(user)] = user.encode()
    b[76:76 + len(host)] = host.encode()
    struct.pack_into("<ii", b, 340, t, 0)
    return bytes(b)
open(sys.argv[1], "wb").write(b"".join([
    rec(2, 0, "~", "reboot", "6.1.0-old", t0),
    rec(7, 100, "pts/0", "olduser", "198.51.100.7", t0 + 60),
    rec(8, 100, "pts/0", "", "", t0 + 3600),
    rec(1, 0, "~", "shutdown", "6.1.0-old", t0 + 7200)]))
PY

(cd "$tmp" && exec ./wtmpdbd) &
pid=$!
for _ in $(seq 50); do [ -S "$tmp/run/socket" ] && break; sleep 0.1; done
export WTMP_SOCKET=$tmp/run/socket
q() { sqlite3 "$tmp/wtmp.db" "$1"; }
fail=0
check() { # check NAME WANT GOT
  if [ "$2" = "$3" ]; then echo "ok: $1"; else echo "FAILED: $1: wanted '$2', got '$3'"; fail=1; fi
}

for args in "" -a -x -R -j "-n 5" arun; do
  check "last $args, through the daemon" "$("$tmp/wtmpdb" last $args)" "$("$wtmp" last $args)"
done
check "boottime" "$("$tmp/wtmpdb" boottime)" "$("$wtmp" boottime)"

open=$(q "SELECT ID FROM wtmp WHERE Type=1 AND Logout IS NULL ORDER BY Login DESC LIMIT 1")
"$wtmp" shutdown
check "shutdown ends the open boot" 1 "$(q "SELECT count(*) FROM wtmp WHERE ID=$open AND Logout IS NOT NULL")"

"$wtmp" boot
mine=$(q "SELECT Type, User, Login, TTY, RemoteHost FROM wtmp ORDER BY ID DESC LIMIT 1")
"$tmp/wtmpdb" boot
theirs=$(q "SELECT Type, User, Login, TTY, RemoteHost FROM wtmp ORDER BY ID DESC LIMIT 1")
# Both take the boot time from the kernel; allow for rounding.
check "boot records what C records" "$(cut -d'|' -f1,2,4,5 <<<"$theirs")" "$(cut -d'|' -f1,2,4,5 <<<"$mine")"
skew=$(( $(cut -d'|' -f3 <<<"$mine") - $(cut -d'|' -f3 <<<"$theirs") ))
check "boot time agrees within a second" 1 "$(( ${skew#-} < 1000000 ))"

"$wtmp" import "$tmp/old-wtmp"
check "import" "1|olduser|pts/0|198.51.100.7|3540" \
  "$(q "SELECT count(*), User, TTY, RemoteHost, (Logout - Login) / 1000000 FROM wtmp WHERE User='olduser'")"
check "import: the old boot, ended by its shutdown" 1 \
  "$(q "SELECT count(*) FROM wtmp WHERE Type=1 AND RemoteHost='6.1.0-old' AND Logout - Login = 7200000000")"

before=$(q "SELECT count(*) FROM wtmp")
"$wtmp" rotate --days 30
archive=$(ls "$tmp"/wtmp_*.db)
moved=$(sqlite3 "$archive" "SELECT count(*) FROM wtmp")
check "rotate moves rows, losing none" "$before" "$(( $(q "SELECT count(*) FROM wtmp") + moved ))"
check "last after all that" "$("$tmp/wtmpdb" last -x)" "$("$wtmp" last -x)"

exit $fail
