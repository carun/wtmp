#!/usr/bin/env python3
"""Makes a database of invented logins to try wtmp on: tests/demo-db.py FILE"""
import random, sqlite3, sys, time

S, H, D = 10**6, 3600 * 10**6, 86400 * 10**6
r = random.Random(7)
now = int(time.time()) * S
db = sqlite3.connect(sys.argv[1])
db.execute("CREATE TABLE wtmp(ID INTEGER PRIMARY KEY, Type INTEGER NOT NULL, User TEXT NOT NULL, "
           "Login INTEGER NOT NULL, Logout INTEGER, TTY TEXT, RemoteHost TEXT, Service TEXT) STRICT")
rows, t, kernel = [], now - 120 * D, 40
midnight = now - (now // S - time.timezone) % 86400 * S
while t < now:
    length = int(r.uniform(2, 12) * D)
    end, crash = t + length, r.random() < .12
    last = end >= now
    rows.append((1, "reboot", t, None if crash or last else end, "~", f"7.0.0-{kernel}-generic", None))
    end = min(end, now)
    day = midnight - (midnight - t) // D * D
    while day < end:
        weekend = time.localtime(day // S).tm_wday >= 5
        for _ in range(r.randint(0, 2) if weekend else r.randint(2, 7)):
            s = day + int(min(23.5, max(6, r.gauss(13, 4))) * H)
            e = s + int(r.lognormvariate(.0, 1.2) * H)
            if not t < s < end: continue
            via = r.choice(["sshd"] * 5 + ["gdm-password"] * 4 + ["login"])
            host = r.choice(["192.168.1.20"] * 6 + ["100.64.0.8"] * 3 + ["laptop.lan"]) if via == "sshd" else ":0" if via[0] == "g" else None
            tty = f"pts/{r.randint(0, 3)}" if via == "sshd" else ":0" if via[0] == "g" else "tty2"
            rows.append((3, "arun", s, None if e >= end else e, tty, host, via))
        if r.random() < .3:
            s = day + int(r.uniform(1, 5) * H)
            if t < s < end: rows.append((3, "deploy", s, min(s + int(r.uniform(.01, .2) * H), end), "pts/5", "10.0.4.17", "sshd"))
        if r.random() < .15:
            s = day + int(r.uniform(9, 20) * H)
            if t < s < end: rows.append((3, r.choice(["kavya", "mani"]), s, min(s + int(r.uniform(.2, 3) * H), end), "pts/6", "172.16.0.9", "sshd"))
        day += D
    t, kernel = end + int(r.uniform(1, 600) * 60 * S) , kernel + r.randint(0, 1)
rows.append((3, "root", now - 9 * D, now - 9 * D + H // 6, "pts/9", "203.0.113.9", "sshd"))
rows.append((3, "deploy", now - 8 * 60 * S, None, "pts/1", "10.0.4.17", "sshd"))
rows.append((3, "arun", now - 3 * H, None, "tty2", None, "gdm-password"))
db.executemany("INSERT INTO wtmp(Type,User,Login,Logout,TTY,RemoteHost,Service) VALUES(?,?,?,?,?,?,?)", rows)
db.commit()
