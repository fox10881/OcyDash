#!/usr/bin/env python3
"""Template theme generator — design workshop for the 640x480 panel.

Generates the sentinel / dashline / vitals template themes as JSON.

    python tools/gen_themes.py              # write tools/out/*.json
    python tools/gen_themes.py --render     # + render JPGs via the real
                                            #   pipeline (cargo example)
    python tools/gen_themes.py --install    # + copy into the live themes
                                            #   dir (hot-reloaded in ~1s)

All three are rotation-180 (the user's panel orientation) and obey the
50px distance-readability floor: no clock/fans/clock-rate widgets, big
temps, ring gauges for loads, real+total memory bar labels.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = os.path.join(HERE, "out")
THEMES_DIR = os.path.join(os.environ.get("APPDATA", ""), "ocydash", "themes")

os.makedirs(OUT, exist_ok=True)


def widget(id, kind, x, y, w, h, font=40, color=(235, 240, 250), dec=1, align="Center",
           bar=False, shape="linear", real=False, total=False, text=None, unit=True):
    k = {"type": kind}
    if kind == "CustomText":
        k["text"] = text or ""
    return {
        "id": id, "kind": k, "x": float(x), "y": float(y), "w": float(w), "h": float(h),
        "font_size": float(font), "color": list(color), "visible": True, "align": align,
        "show_unit": unit, "decimals": dec, "text_override": "",
        "bar": bar, "bar_shape": shape, "bar_bg": [228, 232, 240],
        "bar_fill": [[90, 200, 140], [220, 200, 70], [240, 140, 60], [235, 70, 70]],
        "bar_border": [60, 66, 84], "bar_rounded": True,
        "bar_real_value": real, "bar_show_total": total,
        "sensor_idx": 0,
    }


def theme(name, bg, widgets):
    return {
        "name": name, "rotation": 180, "jpeg_quality": 80,
        "background": {"type": "color", "color": list(bg)},
        "widgets": widgets, "next_id": 100,
    }


CYAN = (95, 205, 255)
MAGENTA = (255, 115, 185)
AMBER = (255, 190, 90)
GREEN = (110, 255, 170)
ORANGE = (255, 175, 70)
BARTXT = (15, 18, 25)      # dark ink on the light linear track
LIGHT = (235, 240, 250)    # light ink for ring centers (drawn over background)


def ringwidget(id, kind, x, y, size, font=48, color=LIGHT, real=False, total=False,
               ringbg=(52, 58, 74), dec=0):
    w = widget(id, kind, x, y, size, size, font=font, color=color, bar=True,
               shape="ring", real=real, total=total, dec=dec)
    w["bar_bg"] = list(ringbg)  # dim track reads better on dark themes
    return w


ws = []
i = 1


def W(*a, **k):
    global i
    ws.append(widget(i, *a, **k))
    i += 1


def R(*a, **k):
    global i
    ws.append(ringwidget(i, *a, **k))
    i += 1


def build(fn):
    global ws, i
    ws = []
    i = 1
    fn()
    return list(ws)


# ---------- sentinel — temps+power top, load rings mid, memory bars bottom ----------
def d1():
    W("CpuTemp", 16, 14, 296, 74, font=64, color=CYAN, dec=0)
    W("GpuTemp", 328, 14, 296, 74, font=64, color=MAGENTA, dec=0)
    W("CpuPower", 16, 92, 296, 50, font=42, color=AMBER, dec=0)
    W("GpuPower", 328, 92, 296, 50, font=42, color=AMBER, dec=0)
    R("CpuLoad", 79, 150, 170, font=48)
    R("GpuLoad", 391, 150, 170, font=48)
    W("RamLoad", 16, 336, 608, 60, font=48, color=BARTXT, bar=True, real=True, total=True)
    W("GpuVramLoad", 16, 406, 608, 60, font=48, color=BARTXT, bar=True, real=True, total=True)


# ---------- dashline — four huge bars dominate ----------
def d2():
    W("CpuLoad", 16, 14, 608, 62, font=50, color=BARTXT, bar=True, dec=0)
    W("GpuLoad", 16, 88, 608, 62, font=50, color=BARTXT, bar=True, dec=0)
    W("RamLoad", 16, 162, 608, 62, font=50, color=BARTXT, bar=True, real=True, total=True)
    W("GpuVramLoad", 16, 236, 608, 62, font=50, color=BARTXT, bar=True, real=True, total=True)
    W("CpuTemp", 16, 318, 296, 66, font=56, color=CYAN, dec=0)
    W("GpuTemp", 328, 318, 296, 66, font=56, color=MAGENTA, dec=0)
    W("CpuPower", 16, 392, 296, 52, font=42, color=AMBER, dec=0)
    W("GpuPower", 328, 392, 296, 52, font=42, color=AMBER, dec=0)


# ---------- vitals — giant temps, rings, memory bars ----------
def d3():
    W("CpuTemp", 24, 18, 272, 104, font=84, color=GREEN, dec=0)
    W("GpuTemp", 344, 18, 272, 104, font=84, color=ORANGE, dec=0)
    W("CpuPower", 24, 116, 272, 54, font=44, color=(255, 210, 120), dec=0)
    W("GpuPower", 344, 116, 272, 54, font=44, color=(255, 210, 120), dec=0)
    R("CpuLoad", 84, 182, 160, font=44)
    R("GpuLoad", 396, 182, 160, font=44)
    W("RamLoad", 16, 356, 608, 52, font=42, color=BARTXT, bar=True, real=True, total=True)
    W("GpuVramLoad", 16, 418, 608, 52, font=42, color=BARTXT, bar=True, real=True, total=True)


THEMES = [
    theme("sentinel", (10, 14, 22), build(d1)),
    theme("dashline", (13, 15, 20), build(d2)),
    theme("vitals", (7, 10, 9), build(d3)),
]


def main():
    do_render = "--render" in sys.argv
    do_install = "--install" in sys.argv

    for t in THEMES:
        p = os.path.join(OUT, t["name"] + ".json")
        with open(p, "w") as f:
            json.dump(t, f, indent=2)
        print("written", p)

        if do_install and THEMES_DIR:
            dst = os.path.join(THEMES_DIR, t["name"] + ".json")
            with open(dst, "w") as f:
                json.dump(t, f, indent=2)
            print("installed ->", dst)

        if do_render:
            jpg = os.path.join(OUT, t["name"] + ".jpg")
            r = subprocess.run(
                ["cargo", "run", "--example", "render_theme", "--", p, jpg],
                cwd=ROOT, capture_output=True, text=True)
            if r.returncode == 0:
                print("rendered", jpg)
            else:
                print("RENDER FAILED for", t["name"], "-", (r.stderr or "")[-200:])

    if not (do_render or do_install):
        print("\nhint: --render draws jpgs through the real pipeline, "
              "--install copies into the live themes dir")


if __name__ == "__main__":
    main()
