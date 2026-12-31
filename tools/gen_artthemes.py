#!/usr/bin/env python3
"""Art-driven theme generator — horizon / blueprint / hexcell.

Depends on the procedurally generated backgrounds in tools/art/
(horizon.py / blueprint.py / hexcell.py — run them first to regenerate
the PNGs, then copy the PNGs next to the theme JSONs). The tiered
bar_fill palettes are the point: every load/memory indicator shifts
green -> yellow -> orange -> red with severity, unlike static themes.

Iterate: python tools/gen_artthemes.py  ->  cargo run --example
render_theme -- <json> out.jpg  (add `full` for the hot state).
"""
import json, os
OUT = r"C:\Users\yahya\AppData\Local\Temp\themes"
THEMES_DIR = r"C:\Users\yahya\AppData\Roaming\ocydash\themes"
os.makedirs(OUT, exist_ok=True)

def widget(id, kind, x, y, w, h, font=40, color=(235,240,250), dec=1, align="Center",
           bar=False, shape="linear", real=False, total=False, text=None, unit=True,
           typeface="Regular", shadow=True, fit=False, label=True,
           bgc=(228,232,240), fills=None, border=(60,66,84), rounded=True):
    k = {"type": kind}
    if kind == "CustomText":
        k["text"] = text or ""
    if fills is None:
        fills = [[90,220,160],[255,220,80],[255,150,60],[255,60,90]]
    return {
        "id": id, "kind": k, "x": float(x), "y": float(y), "w": float(w), "h": float(h),
        "font_size": float(font), "typeface": typeface, "shadow": shadow, "fit_text": fit,
        "clock_seconds": False,
        "color": list(color), "visible": True, "align": align,
        "show_unit": unit, "decimals": dec, "text_override": "",
        "bar": bar, "bar_shape": shape, "bar_label": label, "bar_bg": list(bgc),
        "bar_fill": fills, "bar_border": list(border), "bar_rounded": rounded,
        "bar_real_value": real, "bar_show_total": total,
        "sensor_idx": 0,
    }

def theme(name, bgpath, widgets):
    return {
        "name": name, "rotation": 180, "jpeg_quality": 85,
        "background": {"type": "image", "path": bgpath},
        "widgets": widgets, "next_id": 100,
    }

# palette
WHITE=(255,244,230); CYAN=(0,229,255); PINK=(255,110,150)
AMBER=(255,190,90); DIM=(200,190,220)
TIER_SYNTH=[[90,220,160],[255,220,80],[255,150,60],[255,60,90]]

def build_horizon(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    # clock — big light, warm white, top-left in the sky
    W("Clock", 24,14,300,92, font=84, color=WHITE, typeface="Light", align="Left", shadow=True)
    # floor columns: CPU left x24..310, GPU right x330..616
    for x0,cap,capcol in [(24,"CPU",CYAN),(330,"GPU",PINK)]:
        W("CustomText", x0,282,120,32, font=28, color=capcol, typeface="Bold", align="Left", text=cap, shadow=True)
        kind_t = "CpuTemp" if cap=="CPU" else "GpuTemp"
        kind_p = "CpuPower" if cap=="CPU" else "GpuPower"
        kind_l = "CpuLoad" if cap=="CPU" else "GpuLoad"
        W(kind_t, x0,314,180,72, font=66, color=WHITE, typeface="Bold", dec=0, align="Left")
        W(kind_p, x0+170,344,116,34, font=30, color=AMBER, typeface="Regular", dec=0, align="Right")
        W(kind_l, x0,394,286,22, font=18, bar=True, shape="segments", label=False,
          bgc=(38,24,54), fills=TIER_SYNTH)
    # memory bars full width, tiered linear, real/total labels
    W("RamLoad", 24,426,592,24, font=20, color=(255,244,230), bar=True, real=True, total=True,
      bgc=(38,24,54), fills=TIER_SYNTH)
    W("GpuVramLoad", 24,454,592,24, font=18, color=(255,244,230), bar=True, real=True, total=True,
      bgc=(38,24,54), fills=TIER_SYNTH)
    return theme("horizon", bgabs, ws)


# ---------------- blueprint ----------------
BP_INK=(222,240,255); BP_CYAN=(120,200,255); BP_AMBER=(255,210,120)
TIER_BP=[[80,230,170],[255,220,90],[255,150,70],[255,70,80]]

def build_blueprint(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    for x0,cap in [(24,"CPU"),(330,"GPU")]:
        kind_t = "CpuTemp" if cap=="CPU" else "GpuTemp"
        kind_p = "CpuPower" if cap=="CPU" else "GpuPower"
        kind_l = "CpuLoad" if cap=="CPU" else "GpuLoad"
        # caption beside the chip artwork (chips at ~(105,100)/(535,100) in bg)
        W("CustomText", x0+118,84,110,36, font=32, color=BP_CYAN, typeface="Mono", align="Left", text=cap)
        W(kind_t, x0,150,286,88, font=82, color=BP_INK, typeface="Mono", dec=0, align="Left")
        W(kind_p, x0,244,286,42, font=38, color=BP_AMBER, typeface="Mono", dec=0, align="Left")
        W(kind_l, x0,300,286,24, font=18, bar=True, shape="segments", label=False,
          bgc=(16,38,66), fills=TIER_BP)
    # memory bars — framed feel via wider spacing
    W("RamLoad", 24,362,592,30, font=24, color=BP_INK, bar=True, real=True, total=True,
      bgc=(16,38,66), fills=TIER_BP, typeface="Mono")
    W("GpuVramLoad", 24,404,592,30, font=24, color=BP_INK, bar=True, real=True, total=True,
      bgc=(16,38,66), fills=TIER_BP, typeface="Mono")
    return theme("blueprint", bgabs, ws)


# ---------------- hexcell — the ring-gauge showcase ----------------
HX_INK=(225,238,252); HX_CYAN=(80,200,255); HX_ORANGE=(255,150,70)
TIER_HX=[[70,225,160],[255,215,80],[255,145,55],[255,60,70]]

def build_hexcell(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    # temps top row, big
    W("CpuTemp", 24,18,290,78, font=68, color=HX_CYAN, typeface="Bold", dec=0, align="Center")
    W("GpuTemp", 326,18,290,78, font=68, color=HX_ORANGE, typeface="Bold", dec=0, align="Center")
    # power captions row under temps
    W("CpuPower", 24,100,290,42, font=36, color=(255,200,110), typeface="Regular", dec=0, align="Center")
    W("GpuPower", 326,100,290,42, font=36, color=(255,200,110), typeface="Regular", dec=0, align="Center")
    # tiered ring gauges — the centerpiece
    for x0,kind in [(88,"CpuLoad"),(392,"GpuLoad")]:
        W(kind, x0,150,162,162, font=44, color=HX_INK, bar=True, shape="ring", label=True, dec=0,
          bgc=(30,38,54), fills=TIER_HX)
    # memory bars bottom, tiered linear
    W("RamLoad", 24,342,592,38, font=30, color=(235,244,252), bar=True, real=True, total=True,
      bgc=(30,38,54), fills=TIER_HX, typeface="Bold")
    W("GpuVramLoad", 24,392,592,38, font=30, color=(235,244,252), bar=True, real=True, total=True,
      bgc=(30,38,54), fills=TIER_HX, typeface="Bold")
    return theme("hexcell", bgabs, ws)

for name, builder in [("horizon", build_horizon), ("blueprint", build_blueprint), ("hexcell", build_hexcell)]:
    png = os.path.join(THEMES_DIR, name + ".png")
    t = builder(png)
    p = os.path.join(OUT, name + ".json")
    json.dump(t, open(p,"w"), indent=2)
    print("written", p)
