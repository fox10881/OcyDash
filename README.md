<img width="3837" height="1977" alt="image" src="https://github.com/user-attachments/assets/881e0919-9427-444d-88c2-436f5b22a1d5" />
<img width="1971" height="105" alt="image" src="https://github.com/user-attachments/assets/d6ecfee4-b492-4dbe-b00c-8241138ea469" />

<img width="1827" height="81" alt="Screenshot 2026-11-05 052022" src="https://github.com/user-attachments/assets/702adcdf-e088-45c8-93f4-c18297b31ecb" />



# OcyDash: The Ultimate Custom Driver for Ocypus AIO Coolers

A highly optimized, ultra-lightweight custom driver and UI dashboard built in
Rust for the **Ocypus Sigma PRO L24 240MM AIO Liquid CPU Cooler**
(3.5" LCD, 640×480).

![Rust](https://img.shields.io/badge/built%20with-Rust-orange)
![Platform](https://img.shields.io/badge/platform-Windows-blue)
![License](https://img.shields.io/badge/license-MIT-green)
![RAM](https://img.shields.io/badge/RAM-~14%20MB-brightgreen)
![CPU](https://img.shields.io/badge/CPU-0%25-brightgreen)

---

## Why OcyDash? (The Performance Leap)

The stock monitoring app is an Electron wrapper that keeps a full Chromium
browser alive 24/7 just to push a JPEG to a 640×480 panel — plus a sensor
helper that can silently deadlock for good. OcyDash does the same job in
native Rust — measured side-by-side in Task Manager:

| | Official Software | **OcyDash (headless)** |
|---|---|---|
| RAM (static background) | **~430+ MB** | **~14 MB** |
| RAM (animated GIF) | **~430+ MB** | **~136 MB — fully pre-decoded** |
| CPU (idle) | constant background churn | **absolute 0%** |
| Animated backgrounds | + a ~98%-of-a-core ffmpeg child | **0% — predecoded, no ffmpeg at all** |
| Background processes | multiple helpers | **one** service |

With a static image or solid color, OcyDash is an **ultra-lightweight ~14 MB**
at an absolute 0% CPU — a ~30× footprint win over the vendor bloatware with
an idle processor to match. Animated GIF themes are the *only* case where
RAM climbs to ~136 MB, and that is a deliberate trade: the **layer-caching
+ GIF pre-decoding pipeline** decodes every frame once at load and keeps it
resident, so playback stays at 0% CPU forever instead of paying decode cost
on every frame — the steady-state loop is almost pure `memcpy`. The static
widget layer is composited once, JPEG buffers are reused, and the render
gate only repaints when pixels would actually change.

It stays honest because OcyDash is built as a **dual-mode architecture**:

- **Headless tray service** — the default mode. No GUI framework, no GPU
  context, no Chromium. It owns the serial port, streams frames to the LCD,
  and keeps that ~14 MB (static) / ~136 MB (animated) flat profile at ~0%
  CPU around the clock.
- **On-demand GUI editor** — a separate process spawned only when you click
  *Open Editor*. Edit your theme, close the window, and every byte of GUI
  memory is freed while streaming continues uninterrupted.

## Key Features

- **Zero-Bloat Background Streaming** — runs silently in the system tray;
  right-click for menu, left-click opens the editor.
- **Advanced GUI Editor** — drag-and-drop widgets on the real 640×480 canvas,
  8-way resize handles that scale the font, per-widget colors/alignment/
  decimals, and full theme customization.
- **Rich Hardware Monitoring** — native HWiNFO telemetry via direct FFI
  into `HWiNFO64.dll` (no WMI polling, no flaky .NET helper). Choose
  exactly which sensor to track — CPU, GPU, RAM, Fans, Power — with
  per-widget manual dropdown overrides.
- **Dynamic Progress Bars** — custom-rendered progress pills for
  CPU/GPU/RAM loads with **4-tier conditional fill colors**
  (`<25%` / `<50%` / `<75%` / `≥75%`), plus track, border and rounded-corner
  customization. Switch any bar to a **ring gauge** (circular, clockwise
  from 12 o'clock, supersampled anti-aliased) with shrink-to-fit center
  labels, and memory bars can label themselves in real units —
  `16.3 GB` or `16.3 / 32.0 GB` — instead of a bare percentage.
- **Self-Contained Themes** — saving a theme automatically copies its
  background media (Images/GIFs/Videos) into the theme folder and cleans up
  orphans — share a folder, get a complete theme.
- **Full Arabic Language Support** — proper RTL shaping, contextual letter
  forms and ligatures via `cosmic-text`. Type Arabic into any custom-text
  widget.
- **Usage History Logging** — every sensor snapshot is appended to a daily
  CSV (`%APPDATA%\ocydash\logs`, 7-day retention) at zero marginal cost:
  the values are already in memory for the panel feed, so logging is one
  ~100-byte write per 5s (~1.7 MB/day). Open in Excel, chart any column,
  and audit exactly what your machine was doing while you were away.
- **Run on Startup** — one checkbox registers a highest-privilege Task
  Scheduler logon task, so the elevated tray service starts silently with
  Windows — no UAC prompt at boot.
- **Crash-safe children** — spawned helpers (ffmpeg, sensor feed) are bound
  to a kill-on-close job object, so nothing is ever left running.

## Sensor themes

Select a widget in **OcyDash Editor → Sensor theme** to try GT Racing,
Minimal or Neon. Numeric readings also support Gauge, and the clock includes
GT Clock. Each widget keeps its own selection and colors.

Use **Open folder** to copy a JSON design under a new name. Select the copy,
then edit and save the JSON to preview changes without rebuilding OcyDash.
Press **Ctrl+S** to save the selection in your dashboard. See the
[JSON examples and Arabic guide](assets/skins/README.md) or open
`%APPDATA%\ocydash\SensorThemes`.

## Installation & Usage

1. Download **`OcyDash-Setup-x.x.x.exe`** from the
   [Releases](https://github.com/fox10881/OcyDash/releases) tab.
2. Run the installer — it installs to `%ProgramFiles%\OcyDash` and creates
   Start Menu + Desktop shortcuts.
3. Launch **OcyDash** — the service starts headless: look for the **green
   disc** in your system tray.
4. Right-click the tray icon → **Open Editor** (or use the
   *OcyDash Editor* Start Menu shortcut) to design your theme — every save
   hot-reloads onto the panel instantly.
5. In the editor's top bar, tick **Run on startup** to auto-start the tray
   service at logon.

> **Requirements:** Windows 10/11 x64, **administrator rights** — OcyDash
> embeds a `requireAdministrator` manifest because the HWiNFO sensor driver
> is kernel-level (one consent at launch; the startup task bypasses it at
> logon). The installer bundles `HWiNFO64.dll` and the fallback
> `SystemInfos.exe` helper. If readings are missing, check that the
> official Ocypus Display installer has registered the sensor driver.

## Smart pages

Open **Smart pages** above the canvas. **Create Pulse theme** starts with
four editable layouts for normal use, CPU load, GPU load and both together.
**Create smart copy** keeps the current layout as Home in a new theme and
duplicates it as a starting point for the second page. Edit the duplicate
to make the change visible. Use **Save** or **Ctrl+S** to keep your work.

- **Pages** adds, duplicates, imports or deletes layouts. Import copies the
  source theme's Home widgets. All pages share one background and rotation.
  **Export copy** saves a page as a separate single-page theme.
- **Conditions** sets CPU or GPU usage thresholds and delays. Pulse enters
  at 50% CPU or 80% GPU after 10 seconds and releases at 35% CPU or 60% GPU
  after 20 seconds. You can change every value or add more conditions.
- Link conditions on **Pages** using **All** or **Any**. Drag pages into
  priority order. The first matching page wins, with Home as the fallback.
  Unlinked pages are manual. Missing sensor readings reset the affected rules.
- **Test rules** simulates loads and elapsed time locally. **Pin to LCD**
  temporarily displays the page you're editing. Saving, closing the editor
  or letting the preview expire restores automatic switching.

The service reuses its sensor feed and renders only the selected layout.
Single-page themes keep their original format. Use version 1.11 or later
to edit smart themes, since older editors can discard the additional pages.

## Theme gallery

OcyDash 1.6.1 keeps the L24 JPEG stream at 4:2:0 at every quality setting.
On older builds, set JPEG quality to 85 if the display shows a cropped
checkerboard while the editor looks normal. The gallery defaults to 85.

Open **Theme gallery** in the editor sidebar. **All themes** lists saved
layouts and any originals you have yet to save. Search by name or scroll
through the previews. Opening a saved layout reuses that file. **Originals**
keeps the six factory designs available as fresh editable copies.

The gallery rescans the folder each time it opens. Saved previews use a
snapshot of the sensors, the first frame of a GIF and a plain background
for video layouts. Originals use sample readings. Applying an original
preserves landscape rotation and switches a portrait layout to 0°.

| Design | Main readings |
| --- | --- |
| Nafud | Arabic labels, clock, CPU and GPU temperatures, CPU, GPU and RAM load bars |
| Ronin | CPU and GPU temperatures and loads, RAM usage |
| Midnight | Clock, temperatures and segmented load bars |
| Helix | Dual load gauges, temperatures, RAM and VRAM |
| Orbit | Temperatures and four utilization rings |
| Apex | Temperatures, power, loads, clock and memory |

The six originals use four fill colors per indicator. CPU, GPU, RAM and VRAM
loads each change color independently at 25%, 50% and 75%. Temperature
readings do not control the bars. Edit the four swatches in **Inspector →
Progress bar** to customize a palette.

Use the Inspector to change typeface, shadow, clock seconds and bar labels.
**Fit text inside box** keeps neighboring readings in place when a value
gains a digit. Existing themes keep their original defaults. Use the 1.6
service and editor together for segmented bars and the new text styles.

## Theme Design Guide — the 50px readability floor

The panel is a 3.5" 640×480 LCD, usually mounted inside a PC case and read
from a chair away — **not** a phone held in your hand. Size your text for
the distance you actually read it from:

- **Below ~50px: effectively illegible** at arm's length or further.
  Fine print is wasted pixels — drop the detail entirely rather than
  shrinking it. If a value matters, it deserves ink you can read.
- **50px: the minimum** for anything you glance at (secondary stats).
- **80px+: the sweet spot** for primary values (temperatures, the one
  number you check most). At 80px a reading is legible across the room.

Practical consequences, learned by iteration:

- **Fewer, bigger elements.** You cannot fit twelve readable widgets on
  640×480 — you can fit five or six. Pick what you actually monitor and
  delete the rest; an unreadable widget is noise, not information.
- **Ring gauges carry load readings well** — the arc itself is readable
  shape language even when you squint, and the center label stays big
  because the ring is one compact element instead of a wide bar.
- **Bars need height for their labels** — the in-bar text is capped at
  `h - 8`, so a 50px label wants a ~60px-tall bar.
- **Contrast beats decoration** — bright saturated ink on a near-black
  background reads further than any clever color scheme.
- Clock, fan RPM and clock-rate widgets are the first casualties of the
  floor — include them only if you genuinely read them.

### Iterate on designs without touching the panel

```sh
python tools\gen_themes.py --render    # regenerate + render template themes
cargo run --example render_theme -- theme.json out.jpg
cargo run --example render_theme -- assets/themes/Helix.json preview.jpg full
cargo run --example render_theme -- assets/themes/Helix.json preview.jpg load=75
cargo test --release --example render_theme
```

`examples/render_theme` draws any theme JSON through the **exact production
pipeline** (same shaping, same bars/rings, same JPEG encoder) into a JPEG —
the preview uses the theme's JPEG quality before device rotation.
Use `full` or `dead` as the last argument to test high readings or a lost
sensor feed. The gallery templates in `assets/themes` use sibling PNGs.
Regenerate their matching JPEGs with the default sample after editing.
The gallery creates absolute paths for the installed copies.
`tools/gen_themes.py`
builds the bundled template themes (`sentinel` / `dashline` / `vitals`,
all designed to the 50px floor); `--install` copies them into the live
themes folder, which the service hot-reloads in about a second.

## Build from Source

```sh
cargo run --example make-icon   # first time only — generates assets/ocydash.ico
cargo build --release           # → target\release\ocydash.exe
```

```text
ocydash.exe              headless tray service (default)
ocydash.exe --editor     layout editor
ocydash.exe --port COM5  override the serial port
```

The Windows icon + version info are embedded automatically by `build.rs`
(Windows SDK `rc.exe` auto-detected). Drop a `ffmpeg.exe` into
`vendor\ffmpeg\` before building the installer to bundle video/large-GIF
background support; `installer\ocydash.nsi` builds the setup exe with NSIS.

## How It Works

The panel speaks USB CDC-ACM @ 2,000,000 baud. Frames are wrapped in a
`55 AA | u16 len | key | payload | u16 cksum` packet; live mode (`0x11`)
carries `[u32 len | JPEG | u16 sum]` at ~80 KB/frame. OcyDash composites
your theme → rotates → JPEG-encodes → streams the latest frame to COM3 while
the sensor feed updates in the background. Full protocol notes in
[`AGENTS.md`](AGENTS.md).

## License

MIT — see [`LICENSE`](LICENSE). Community project, not affiliated with the
hardware vendor.
