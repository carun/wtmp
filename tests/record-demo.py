#!/usr/bin/env python3
"""Records the dashboard on invented logins as the README's animation.
    tests/demo-db.py demo.db && tests/record-demo.py demo.db docs/demo.gif
Needs tmux, Pillow, the DejaVu fonts and a release build."""
import os, re, subprocess, sys, tempfile, time
from PIL import Image, ImageDraw, ImageFont

DB, OUT = sys.argv[1], sys.argv[2]
COLS, ROWS = 100, 30
WTMP = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target", "release", "wtmp")
# Settings chosen during the recording, such as the theme, go here, not to yours.
CONFIG = tempfile.mkdtemp()
font = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 14)
CW, CH = 8, 17
BG, FG = "#1a1b26", "#c0caf5"

def tmux(*a): return subprocess.run(["tmux", *a], capture_output=True, text=True).stdout

def render(text):
    im = Image.new("RGB", (CW * COLS, CH * ROWS), BG)
    d = ImageDraw.Draw(im)
    for y, line in enumerate(text.split("\n")[:ROWS]):
        x, fg, bg = 0, FG, BG
        for part in re.split(r"(\x1b\[[0-9;:]*m)", line):
            m = re.match(r"\x1b\[([0-9;:]*)m", part)
            if m:
                p = [int(v or 0) for v in re.split("[;:]", m[1])]
                i = 0
                while i < len(p):
                    n = p[i]
                    if n == 0: fg, bg = FG, BG
                    elif n in (38, 48) and i + 4 < len(p) and p[i + 1] == 2:
                        c = "#%02x%02x%02x" % tuple(p[i + 2:i + 5]); i += 4
                        if n == 38: fg = c
                        else: bg = c
                    elif n == 39: fg = FG
                    elif n == 49: bg = BG
                    i += 1
                continue
            for ch in part:
                if x >= COLS: break
                d.rectangle([x * CW, y * CH, x * CW + CW - 1, y * CH + CH - 1], fill=bg)
                if ch in "█▇▆▅▄▃▂▁":
                    h = CH * ("▁▂▃▄▅▆▇█".index(ch) + 1) // 8
                    d.rectangle([x * CW, y * CH + CH - h, x * CW + CW - 1, y * CH + CH - 1], fill=fg)
                elif ch != " ":
                    d.text((x * CW, y * CH + 1), ch, font=font, fill=fg)
                x += 1
    return im

# Keys to send, and how long to show the screen after them, in ms.
steps = [
    ([], 2600),
    (["Left"], 500), (["Left"], 500), (["Up"], 900),
    (["Enter"], 2400),                 # open that day: its hours
    (["Escape"], 1200),                # back to 30 days
    (["t"], 900), (["Down"], 500), (["Enter"], 2200),   # 90 days
    (["w"], 2200), (["w"], 600),       # a typical week, and back
    (["Tab"], 900), (["Right"], 900), (["Right"], 1600),  # rankings by source, service
    (["2"], 1600),
] + [([c], 140) for c in "/user:deploy"] + [
    (["Enter"], 2000),
    (["3"], 2200), (["4"], 2000), (["5"], 2200),
    (["Escape"], 900), (["1"], 1200),
    (["T"], 700), (["Down"], 700), (["Down"], 700), (["Down"], 700), (["Enter"], 1800),
    (["1"], 2600),
]

tmux("kill-session", "-t", "demo")
tmux("new-session", "-d", "-s", "demo", "-x", str(COLS), "-y", str(ROWS),
     f"COLORTERM=truecolor XDG_CONFIG_HOME={CONFIG} {WTMP} -f {DB}")
time.sleep(1)
frames, durations = [], []
for keys, hold in steps:
    for k in keys:
        tmux("send-keys", "-t", "demo", k)
    time.sleep(0.35)
    shot = tmux("capture-pane", "-e", "-p", "-t", "demo")
    frames.append(render(shot)); durations.append(hold)
tmux("kill-session", "-t", "demo")

# One shared palette keeps the file small and the colours steady.
pal = frames[0].quantize(colors=128, method=Image.Quantize.MEDIANCUT)
q = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in frames]
q[0].save(OUT, save_all=True, append_images=q[1:], duration=durations, loop=0, optimize=True)
print(len(frames), "frames")
