#!/usr/bin/env python3
"""Fetch AI art backgrounds (pollinations.ai, free/no-key) and prepare them
for the 640x480 panel: crop square -> 4:3, drop the watermark strip,
scrim the data zones for text contrast."""
import sys, os
from PIL import Image, ImageDraw, ImageFilter

def crop_43(im, vbias=0.5):
    """crop square-ish art to 4:3 — vbias 0=top window .. 1=bottom window"""
    w, h = im.size
    target = int(w * 0.75)          # 4:3 height for full width
    if target > h:                  # too tall already — crop width instead
        target_w = int(h * 4 / 3)
        x0 = (w - target_w) // 2
        return im.crop((x0, 0, x0 + target_w, h))
    span = h - target
    y0 = int(span * vbias)
    return im.crop((0, y0, w, y0 + target))

def scrim(im, boxes, color=(0, 0, 0), strength=110, blur=30):
    """soft dark gradient blobs behind data zones (x,y,w,h in 640-space)"""
    im = im.convert("RGBA")
    sc = Image.new("RGBA", im.size, (0, 0, 0, 0))
    d = ImageDraw.Draw(sc)
    sx, sy = im.size[0] / 640, im.size[1] / 480
    for (x, y, w, h) in boxes:
        d.rounded_rectangle([x*sx, y*sy, (x+w)*sx, (y+h)*sy], radius=18*sx,
                            fill=color + (strength,))
    sc = sc.filter(ImageFilter.GaussianBlur(blur * sx))
    return Image.alpha_composite(im, sc).convert("RGB")

def finish(src_path, out_path, vbias=0.5, boxes=(), strength=110):
    im = Image.open(src_path).convert("RGB")
    im = crop_43(im, vbias)
    im = im.resize((640, 480), Image.LANCZOS)
    if boxes:
        im = scrim(im, boxes, strength=strength)
    im.save(out_path)
    print("finished", out_path)

if __name__ == "__main__":
    finish(*sys.argv[1:])
