#!/usr/bin/env python3
"""Blueprint — engineering schematic background, 640x480 (2x supersampled)."""
import math, random
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H, SS = 640, 480, 2
w, h = W * SS, H * SS
random.seed(11)
INK = (168, 214, 255)        # cyan-white technical ink

img = Image.new("RGB", (w, h), (0, 0, 0))
dr = ImageDraw.Draw(img)
# vertical gradient: deep blue center-top -> darker edges
for row in range(h):
    t = row / h
    c0, c1 = (12, 52, 104), (5, 24, 52)
    dr.line([0, row, w, row], fill=tuple(int(c0[i] + (c1[i] - c0[i]) * t) for i in range(3)))

ov = Image.new("RGBA", (w, h), (0, 0, 0, 0))
d = ImageDraw.Draw(ov)

def line(x0, y0, x1, y1, a=46, wd=1):
    d.line([x0*SS, y0*SS, x1*SS, y1*SS], fill=INK + (a,), width=wd*SS)

def dashed(x0, y0, x1, y1, a=80, wd=1, dash=6, gap=5):
    x0, y0, x1, y1 = x0*SS, y0*SS, x1*SS, y1*SS
    length = math.hypot(x1-x0, y1-y0)
    if length == 0: return
    dx, dy = (x1-x0)/length, (y1-y0)/length
    t = 0
    while t < length:
        t2 = min(t + dash*SS, length)
        d.line([x0+dx*t, y0+dy*t, x0+dx*t2, y0+dy*t2], fill=INK+(a,), width=wd*SS)
        t = t2 + gap*SS

def dashed_rect(x, y, rw, rh, a=90):
    dashed(x, y, x+rw, y, a); dashed(x+rw, y, x+rw, y+rh, a)
    dashed(x+rw, y+rh, x, y+rh, a); dashed(x, y+rh, x, y, a)

def crosshair(cx, cy, r=10, a=140):
    line(cx-r, cy, cx+r, cy, a); line(cx, cy-r, cx, cy+r, a)
    d.ellipse([(cx-4)*SS, (cy-4)*SS, (cx+4)*SS, (cy+4)*SS], outline=INK+(a,), width=SS)

# ---- fine grid mesh ----
for gx in range(0, W+1, 16):
    line(gx, 0, gx, H, a=13 if gx % 80 else 42)
for gy in range(0, H+1, 16):
    line(0, gy, W, gy, a=13 if gy % 80 else 42)

# ---- corner registration marks ----
for cx, cy in [(18, 18), (W-18, 18), (18, H-18), (W-18, H-18)]:
    crosshair(cx, cy)

# ---- big dashed construction circles, upper right + lower left ----
for cx, cy, r in [(530, 110, 130), (110, 420, 100)]:
    steps = 72
    for i in range(steps):
        if i % 2: continue
        a0 = i/steps*2*math.pi; a1 = (i+0.8)/steps*2*math.pi
        d.arc([(cx-r)*SS, (cy-r)*SS, (cx+r)*SS, (cy+r)*SS],
              math.degrees(a0), math.degrees(a1), fill=INK+(60,), width=SS)

# ---- schematic chip outlines (line-art ICs with pins) ----
def chip(cx, cy, cw=86, chh=66, pins=6, a=110):
    x0, y0 = cx-cw/2, cy-chh/2
    dashed_rect(x0, y0, cw, chh, a)
    # inner die
    dashed_rect(x0+cw*0.28, y0+chh*0.25, cw*0.44, chh*0.5, int(a*0.8))
    for p in range(pins):
        t = (p+0.5)/pins
        for xx, yy, dx, dy in [(x0+cw*t, y0, 0, -8), (x0+cw*t, y0+chh, 0, 8)]:
            line(xx, yy, xx+dx, yy+dy, a=int(a*0.9))
chip(105, 100)
chip(535, 100, cw=100, chh=72, pins=7)

# ---- dimension lines along the bottom ----
def dimline(x0, x1, y, a=100):
    line(x0, y, x1, y, a)
    for x in (x0, x1):
        line(x, y-4, x, y+4, a)
        line(x-4, y-4, x, y+4, a)  # arrow-ish tick
        line(x+4, y-4, x, y+4, a)
dimline(30, 290, 470)
dimline(350, 610, 470)

img = Image.alpha_composite(img.convert("RGBA"), ov)

# soft vignette darkening at edges for contrast
vig = Image.new("L", (w, h), 0)
vd = ImageDraw.Draw(vig)
vd.rectangle([w*0.06, h*0.06, w*0.94, h*0.94], fill=255)
vig = vig.filter(ImageFilter.GaussianBlur(90*SS))
dark = Image.new("RGBA", (w, h), (2, 8, 20, 255))
img = Image.composite(img, dark, vig).convert("RGB")

img = img.resize((W, H), Image.LANCZOS)
out = r"E:\Project\Ocypus Display rust\tools\art\blueprint.png"
img.save(out)
print("saved", out)
