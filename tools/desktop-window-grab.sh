#!/bin/bash
# Capture the desktop shell's visible window from the X server while a
# validation drive runs — the visible-evidence complement to the hash
# oracle (proves pixels actually reached the screen, not just the ring
# buffer). Usage: desktop-window-grab.sh OUT.png [delay_seconds]
export DISPLAY="${DISPLAY:-:0}"
OUT=${1:-/tmp/window-grab.png}
DELAY=${2:-5}
sleep "$DELAY"
# Find the leaflegacy window geometry through python-xlib and capture
# that region of the root window with ffmpeg.
python3 - "$OUT" <<'PYEOF'
import sys, subprocess
from Xlib import X, display

out = sys.argv[1]
d = display.Display()
root = d.screen().root
found = []

def walk(win):
    try:
        name = win.get_wm_name()
    except Exception:
        name = None
    if name and "leaflegacy" in name:
        geom = win.get_geometry()
        # translate to root coordinates
        coords = win.translate_coords(root, 0, 0)
        found.append((coords.x, coords.y, geom.width, geom.height, name))
    for child in win.query_tree().children:
        walk(child)

walk(root)
if not found:
    print("grab: no leaflegacy window found", file=sys.stderr)
    sys.exit(1)
x, y, w, h, name = found[0]
x = max(0, x)
y = max(0, y)
print(f"grab: window `{name}` at {x},{y} {w}x{h}")
subprocess.run([
    "ffmpeg", "-y", "-loglevel", "error",
    "-f", "x11grab", "-video_size", f"{w}x{h}", "-i", f":0+{x},{y}",
    "-frames:v", "1", "-update", "1", out,
], check=True)
print("grab: wrote", out)
PYEOF
