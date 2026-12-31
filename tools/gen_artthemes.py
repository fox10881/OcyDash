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


# ---------------- katana / neon / tsunami — AI art themes ----------------
K_CHAR=(34,27,23); K_RED=(176,38,32); K_RUST=(148,72,26)
TIER_PAPER=[[42,140,80],[190,150,20],[215,95,25],[190,30,30]]
N_CYAN=(90,230,255); N_MAG=(255,120,200); N_WHITE=(240,246,255)
TIER_NEON=[[80,235,170],[255,225,85],[255,150,60],[255,55,80]]
T_INK=(232,244,252); T_CYAN=(120,230,255)
TIER_SEA=[[80,230,180],[255,220,90],[255,150,65],[255,60,75]]

def build_katana(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    # vertical ink column on the paper matte (x 8..258), print sits right
    for y0,cap in [(30,"CPU"),(222,"GPU")]:
        kind_t = "CpuTemp" if cap=="CPU" else "GpuTemp"
        kind_p = "CpuPower" if cap=="CPU" else "GpuPower"
        kind_l = "CpuLoad" if cap=="CPU" else "GpuLoad"
        W("CustomText", 20,y0,110,32, font=28, color=K_RED, typeface="Serif", align="Left", text=cap, shadow=False)
        W(kind_t, 18,y0+30,240,70, font=64, color=K_CHAR, typeface="Serif", dec=0, align="Left", shadow=False)
        W(kind_p, 20,y0+104,150,32, font=27, color=K_RUST, typeface="Serif", dec=0, align="Left", shadow=False)
        W(kind_l, 20,y0+142,238,16, font=16, bar=True, shape="segments", label=False,
          bgc=(199,188,166), fills=TIER_PAPER, shadow=False)
    # memory bars bottom — full width under everything
    W("RamLoad", 16,428,608,24, font=21, color=K_CHAR, bar=True, real=True, total=True,
      bgc=(199,188,166), fills=TIER_PAPER, typeface="Serif", shadow=False)
    W("GpuVramLoad", 16,454,608,24, font=21, color=K_CHAR, bar=True, real=True, total=True,
      bgc=(199,188,166), fills=TIER_PAPER, typeface="Serif", shadow=False)
    return theme("katana", bgabs, ws)

def build_neon(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    # top strip — temps big cyan/magenta over the dark sky
    W("CpuTemp", 24,14,290,76, font=68, color=N_CYAN, typeface="Bold", dec=0, align="Left")
    W("GpuTemp", 326,14,290,76, font=68, color=N_MAG, typeface="Bold", dec=0, align="Right")
    W("CpuPower", 24,94,290,36, font=30, color=(255,205,120), dec=0, align="Left")
    W("GpuPower", 326,94,290,36, font=30, color=(255,205,120), dec=0, align="Right")
    # bottom data deck over the wet asphalt — segmented loads + memory
    W("CpuLoad", 24,332,286,20, font=16, bar=True, shape="segments", label=False,
      bgc=(20,26,40), fills=TIER_NEON)
    W("GpuLoad", 330,332,286,20, font=16, bar=True, shape="segments", label=False,
      bgc=(20,26,40), fills=TIER_NEON)
    W("RamLoad", 24,384,592,28, font=24, color=N_WHITE, bar=True, real=True, total=True,
      bgc=(20,26,40), fills=TIER_NEON, typeface="Bold")
    W("GpuVramLoad", 24,422,592,28, font=24, color=N_WHITE, bar=True, real=True, total=True,
      bgc=(20,26,40), fills=TIER_NEON, typeface="Bold")
    return theme("neon", bgabs, ws)

def build_tsunami(bgabs):
    ws=[]; i=[1]
    def W(*a,**k):
        ws.append(widget(i[0],*a,**k)); i[0]+=1
    # temps top corners big, power under — vortex stays clean
    W("CpuTemp", 20,12,240,72, font=64, color=T_CYAN, typeface="Bold", dec=0, align="Left")
    W("GpuTemp", 380,12,240,72, font=64, color=T_INK, typeface="Bold", dec=0, align="Right")
    W("CpuPower", 20,88,240,34, font=28, color=(255,210,130), dec=0, align="Left")
    W("GpuPower", 380,88,240,34, font=28, color=(255,210,130), dec=0, align="Right")
    # segmented loads tucked into the dark trough above the memory bars
    W("CpuLoad", 24,372,286,16, font=16, bar=True, shape="segments", label=False,
      bgc=(14,30,44), fills=TIER_SEA)
    W("GpuLoad", 330,372,286,16, font=16, bar=True, shape="segments", label=False,
      bgc=(14,30,44), fills=TIER_SEA)
    # memory bars bottom — dark trough zone
    W("RamLoad", 24,410,592,28, font=24, color=T_INK, bar=True, real=True, total=True,
      bgc=(14,30,44), fills=TIER_SEA, typeface="Bold")
    W("GpuVramLoad", 24,444,592,28, font=24, color=T_INK, bar=True, real=True, total=True,
      bgc=(14,30,44), fills=TIER_SEA, typeface="Bold")
    return theme("tsunami", bgabs, ws)

for name, builder in [("horizon", build_horizon), ("blueprint", build_blueprint), ("hexcell", build_hexcell), ("katana", build_katana), ("neon", build_neon), ("tsunami", build_tsunami)]:
    png = os.path.join(THEMES_DIR, name + ".png")
    t = builder(png)
    p = os.path.join(OUT, name + ".json")
    json.dump(t, open(p,"w"), indent=2)
    print("written", p)
