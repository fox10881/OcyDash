#!/usr/bin/env python3
"""Hexcell — dark sci-fi HUD background, 640x480 (2x supersampled).
Hexagon mesh blooming at edges, corner-bracket framing, scanlines."""
import math, random
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H, SS = 640, 480, 2
w, h = W*SS, H*SS
random.seed(23)

img = Image.new("RGB", (w, h), (10, 13, 22))
dr = ImageDraw.Draw(img)
# subtle radial center glow
for row in range(h):
    forband = row  # cheap vertical gradient instead of radial (speed)
    t = row/h
    c = (int(10+6*t), int(13+8*t), int(22+10*t))
    dr.line([0, row, w, row], fill=c)

ov = Image.new("RGBA", (w, h), (0,0,0,0))
d = ImageDraw.Draw(ov)

def hexagon(cx, cy, r):
    pts = [(cx + r*math.cos(math.radians(60*k-30)), cy + r*math.sin(math.radians(60*k-30))) for k in range(6)]
    return pts

# ---- hex mesh: brighter toward edges, dimming center ----
hexr = 26*SS
dx = math.sqrt(3) * hexr          # pointy-top tiling: sqrt(3)*r horizontal
dy = 1.5 * hexr                   # 1.5r vertical, alternate rows half-shifted
row = 0
y = -hexr
while y < h + hexr:
    xoff = (dx / 2) if row % 2 else 0
    x = -hexr + xoff
    while x < w + hexr:
        # edge bloom: alpha stronger far from center
        nx, ny = x/w - 0.5, y/h - 0.5
        dist = math.hypot(nx, ny)
        a = int(max(0, (dist - 0.18)) * 200)
        a = min(a, 110)
        if a > 4:
            pts = hexagon(x, y, hexr*0.96)
            d.polygon(pts, outline=(80, 200, 255, a), width=SS)
        x += dx
    y += dy
    row += 1

# occasional filled accent hexes — sparse random
for _ in range(14):
    x = random.uniform(0, w); y = random.uniform(0, h)
    nx, ny = x/w - 0.5, y/h - 0.5
    if math.hypot(nx, ny) < 0.3: continue
    pts = hexagon(x, y, hexr*0.6)
    d.polygon(pts, fill=(80, 200, 255, 14))

img = Image.alpha_composite(img.convert("RGBA"), ov)

# ---- scanlines, very subtle ----
sc = Image.new("RGBA", (w, h), (0,0,0,0))
sd = ImageDraw.Draw(sc)
for yy in range(0, h, 4*SS):
    sd.line([0, yy, w, yy], fill=(0, 0, 0, 28), width=SS)
img = Image.alpha_composite(img, sc)

# ---- glow bloom pass on the hexes ----
glowlayer = ov.filter(ImageFilter.GaussianBlur(6*SS))
img = Image.alpha_composite(img, glowlayer)

img = img.convert("RGB").resize((W, H), Image.LANCZOS)
out = r"E:\Project\Ocypus Display rust\tools\art\hexcell.png"
img.save(out)
print("saved", out)
