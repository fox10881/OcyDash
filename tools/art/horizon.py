#!/usr/bin/env python3
"""Horizon — procedural synthwave background for the 640x480 panel.
Rendered at 2x and downscaled for clean anti-aliasing."""
import math, random
import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H, SS = 640, 480, 2          # canvas + supersample factor
w, h = W * SS, H * SS
HORIZON = int(268 * SS)         # horizon line y
random.seed(7)

def lerp(a, b, t): return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))

img = np.zeros((h, w, 3), dtype=np.float32)

# ---- sky gradient: deep indigo -> purple -> hot pink -> orange band ----
stops = [   # (y_fraction_of_sky, rgb)
    (0.00, (16, 4, 40)),
    (0.45, (61, 15, 92)),
    (0.78, (168, 32, 110)),
    (0.95, (255, 80, 90)),
    (1.00, (255, 150, 70)),
]
ys = np.arange(h)[:, None] / HORIZON
sky = np.zeros((h, 3), dtype=np.float32)
for row in range(h):
    t = min(row / HORIZON, 1.0)
    for i in range(len(stops) - 1):
        y0, c0 = stops[i]; y1, c1 = stops[i + 1]
        if y0 <= t <= y1:
            f = (t - y0) / max(y1 - y0, 1e-6)
            sky[row] = [c0[j] + (c1[j] - c0[j]) * f for j in range(3)]
            break
    else:
        sky[row] = stops[-1][1] if t >= 1 else stops[0][1]
img[:] = sky[:, None, :]

# ---- stars in the upper sky ----
im = Image.fromarray(np.clip(img, 0, 255).astype(np.uint8))
dr = ImageDraw.Draw(im)
for _ in range(130):
    x = random.uniform(0, w); y = random.uniform(0, HORIZON * 0.55)
    b = random.uniform(0.25, 1.0); r = random.choice([1, 1, 1, 2]) * SS / 2
    c = int(255 * b)
    dr.ellipse([x - r, y - r, x + r, y + r], fill=(c, c, min(c + 20, 255)))

# ---- sun: gradient disc + scanline slits, center-x, sitting on horizon ----
sun_cx, sun_cy, sun_r = w * 0.5, HORIZON, 118 * SS
sun = Image.new("RGBA", (w, h), (0, 0, 0, 0))
sd = ImageDraw.Draw(sun)
steps = 60
for i in range(steps, 0, -1):
    rr = sun_r * i / steps
    t = i / steps
    col = lerp((255, 236, 160), (255, 110, 60), t)   # hot core -> orange rim
    sd.ellipse([sun_cx - rr, sun_cy - rr, sun_cx + rr, sun_cy + rr], fill=col + (255,))
# scanline slits — wider toward the bottom of the disc
mask = Image.new("L", (w, h), 0)
md = ImageDraw.Draw(mask)
yy = sun_cy - sun_r * 0.75  # slits across the visible band
while yy < sun_cy + sun_r:
    depth = (yy - sun_cy) / sun_r                        # 0 center .. 1 rim
    gap = max(int((1.2 + depth * 7) * SS), 1)
    md.rectangle([0, yy, w, yy + gap], fill=255)
    yy += gap + max(int((7 - depth * 5) * SS), 2)
sun.putalpha(Image.composite(Image.new("L", (w, h), 0), sun.split()[3], mask))
im.paste(sun, (0, 0), sun)

# sun glow
glow = Image.new("RGBA", (w, h), (0, 0, 0, 0))
gd = ImageDraw.Draw(glow)
gd.ellipse([sun_cx - sun_r, sun_cy - sun_r * 0.9, sun_cx + sun_r, sun_cy + sun_r * 0.4],
           fill=(255, 90, 80, 70))
glow = glow.filter(ImageFilter.GaussianBlur(40 * SS))
im = Image.alpha_composite(im.convert("RGBA"), glow).convert("RGB")

# ---- floor: dark base + perspective grid ----
dr = ImageDraw.Draw(im)
dr.rectangle([0, HORIZON, w, h], fill=(10, 4, 24))
grid = Image.new("RGBA", (w, h), (0, 0, 0, 0))
gr = ImageDraw.Draw(grid)
vpx, vpy = w * 0.5, HORIZON                      # vanishing point
# verticals converging to VP
for i in range(-14, 15):
    x_bottom = vpx + i * (w * 0.115)
    gr.line([vpx, vpy, x_bottom, h], fill=(0, 229, 255, 200), width=int(1.4*SS))
# horizontals, spacing grows quadratically toward viewer
t = 0.0
yy = vpy
while yy < h:
    t += 1
    yy = vpy + (t ** 2.35) * SS * 0.9
    if yy >= h: break
    a = int(90 + 160 * (yy - vpy) / (h - vpy))
    gr.line([0, yy, w, yy], fill=(0, 229, 255, a), width=int(1.4*SS))
grid = grid.filter(ImageFilter.GaussianBlur(0.7 * SS))
im = Image.alpha_composite(im.convert("RGBA"), grid)

# horizon glow line
hl = Image.new("RGBA", (w, h), (0, 0, 0, 0))
hd = ImageDraw.Draw(hl)
hd.line([0, HORIZON, w, HORIZON], fill=(255, 110, 210, 255), width=3 * SS)
hl = hl.filter(ImageFilter.GaussianBlur(2.5 * SS))
im = Image.alpha_composite(im, hl)

# vignette
vig = Image.new("L", (w, h), 0)
vd = ImageDraw.Draw(vig)
vd.ellipse([-w * 0.25, -h * 0.25, w * 1.25, h * 1.25], fill=255)
vig = vig.filter(ImageFilter.GaussianBlur(120 * SS))
black = Image.new("RGBA", (w, h), (0, 0, 0, 255))
im = Image.composite(im, black, vig).convert("RGB")

im = im.resize((W, H), Image.LANCZOS)
out = r"E:\Project\Ocypus Display rust\tools\art\horizon.png"
im.save(out)
print("saved", out)
