# Ocypus Sigma PRO L24 — reverse-engineering notes & build guide

## Device identity

| Field | Value |
|---|---|
| VID / PID | `0x33C3 / 0x7789` (USB CDC-ACM serial, shows as COM3) |
| Panel | `TXW818-NV3052C-3.5inch-hor`, 640x480, fw 2.9 |
| Link | serial @ **2,000,000 baud**, 8N1, DTR=1 |
| Brand config | `appConstant.js -> Ocypus_Display`: vid `33C3`, pid `7789`, render `highPerformance`, brightnessRatio 0.8 |

## Wire protocol (verified live via `tools/probe.py` / `tools/send_frame.py`)

Command frame (host→device):
```
55 AA | len_lo len_hi | key | payload... | sum_lo sum_hi
len  = payload_len + 7        (little-endian)
sum  = sum(all bytes) & 0xFFFF (little-endian)
```
Response: same layout; byte 4 echoes the key; payload = UTF-8 JSON
(`{"cmd":"info","data":{...}}`) or 1-byte status (0x00 = ok, 01-07 = errors).

Keys seen in `main/_baseClass/device.js`:
- `0x01` restart · `0x03` setLight · `0x06` getDeviceInfo · `0x0C` OTA
- `0x11` enter live/show mode (also 1.5s keepalive)
- `0x14` motionBeforeOffScreen · `0x15` motionTimeout · `0x20` setRegion
- `0x21` close · `0x23` setSerialNum · `0x25` motor · `0x26` rtPlayTimeout

Live stream (fw > 2.8, non-SPI models):
```
send cmd 0x11  → then per frame:
[u32 LE jpeg_len][jpeg bytes][u16 LE sum(size+jpeg)]
jpeg capped at ~80KB (quality auto-reduced). raw 20KB chunks are only for
file uploads/OTA. Clear = raw FF D9 FF D9.
```
SPI models (`model` contains `2.99`, `TXW813-ST7789-2.8inch`, `qspi`) stream
raw big-endian RGB565 instead — L24 is NOT SPI (model = TXW818-NV3052C).

## Sensor feed

**Native HWiNFO FFI (current):** `src/hwinfo.rs` loads `HWiNFO64.dll`
directly (ordinals 863=Init, 723=Count, 366=ReadDataFromSensor,
840=GetSensorName, 906=GetSensorValue — signatures from the decompiled
CPUIDSDK delegates). One discovery sweep caches ~229 valid
(sensor,type,index) slots; each tick re-reads only those. The writer
owner emits `OcypusRust.bin` in the SAME [u32 len][JSON] schema the
vendor helper used — readers (editor when headless owns) adopt it
unchanged. `SENSOR_READ_RESULT` is ~464 bytes (bool IsValid, double
value, char[32] units, SENSOR_INFO with location enums + two char[128]
names) — a smaller struct = heap corruption. Loc enums: 10=System
(Physical Memory Used/Available/Load MB), 11=CPU (Tctl/Tdie idx0,
Package Power, Total CPU Usage idx17), 12=MOBO (fans: "CPU" header =
AIO, "System 2" = pump), 13=GPU (temp/power/fans/clock; NVIDIA 5070 Ti
= discrete via `checked`), 15=disk, 22=cooler. NEVER call DeInit —
it segfaults in probes; process exit reclaims the driver client.

**Why native:** `SystemInfos.exe` (the .NET wrapper) silently deadlocks
on this hardware — `HWInfo.Init(0)` fails, `WriteLog` is a no-op, and
after 20 retries the worker `Thread.Sleep(-1)`s forever while a PARALLEL
WMI task prints the misleading `[DEBUG] PCI\VEN_1002` lines (the stall
is NOT in display enumeration). Survives reboot; the official exe hangs
identically from its own directory. The DLL engine itself is fine —
Init(0)=0, all sensors stream.

**Helper fallback (dormant):** if `Hwinfo::init()` fails (missing DLL /
driver), the writer falls back to spawning `SystemInfos.exe` per below.

**Helper details (fallback path):** official app spawns
`resources/main/SDK/VC#/SystemInfos/.../SystemInfos.exe
<name> <diskScanIntervalSeconds> <skipDisk>` (verified via .NET metadata:
`get/set_DiskReadIntervalSeconds`, `SkipDiskSensor`,
`HWi_FLAG_DRIVE_SCAN_DISABLE` — `1800` = 30-min disk rescan, `0` =
don't skip; NOT a lifetime, no self-terminate). Helper writes
`%TEMP%\<name>.bin` = `u32 LE len + UTF-8 JSON` via **memory-mapped file**
(content updates live, mtime frozen — never use mtime for freshness).
`cpuLayout.temperature_list[]` → `CPU (Tctl/Tdie)`, `CPU Die (average)`,
`CPU CCD1 (Tdie)`; `systemTime` field advances ≈ every 1-2s → aliveness test.
`SystemInfos.exe` requires elevation (manifest) and is driver-protected
(can't be killed non-admin). `ocydash.exe` itself embeds
`requireAdministrator` (`assets/ocydash.manifest` → `1 24` in
`assets/ocydash.rc`), so the direct `Command::new` spawn inherits the
admin token with no UAC; the powershell `Start-Process` fallback remains
for non-elevated edge cases.

Helper/ffmpeg resolution (`src/deps.rs` `resolve(rels)`): tries every
candidate against the exe dir first (production layout), then each
ancestor upward (dev layout — `target\release` walks up to the
workspace root so `vendor\ffmpeg\ffmpeg.exe`,
`vendor\SystemInfos\SystemInfos.exe`, and a workspace `resources\` SDK
tree all resolve). Final fallbacks: official `HELPER_DIR` for the
sensor helper, the vendor app's asar ffmpeg for video.
Spawn pins `current_dir` to the helper's own folder and forces
`TEMP`/`TMP` = `user_temp()` (USERPROFILE\AppData\Local\Temp) so the
bin lands exactly where `bin_path`/`bin_candidates` read — immune to
Task Scheduler env mangling.
`SysSample.alive`: false → widgets render "---" and bars draw empty —
only a fresh bin parse sets it true; the sensor thread publishes one
dead sample on the alive→dead transition so stale values never freeze.
`slog()` appends feed events to %APPDATA%\ocydash\sensors.log — the
windowless build's only production diagnostics; check it first when
sensors stay "---".

Heartbeat recovery (`SensorFeed.recover`): feed static >5s (`STALE_AFTER`)
→ `ensure()` rescans all `Ocypus*.bin` writers across every temp root —
explicit `USERPROFILE\AppData\Local\Temp` + `C:\Users\<user>\AppData\Local
\Temp` (ground truth under elevation/Task Scheduler), `LOCALAPPDATA\Temp`,
`temp_dir()`, `C:\Windows\Temp` — → nothing alive → `taskkill /F /IM
SystemInfos.exe` (clean slate — any survivor is a zombie) → respawn.
`SPAWN_GRACE` (40s): a spawned helper is never killed inside the window —
covers HWiNFO kernel-driver init (first write can lag 30s+) and caps
respawn frequency. Killing earlier = the write-once-then-die loop.

Single writer (`Local\OcyDashSensorWriter` mutex): headless AND the
editor each run a feed but only ONE may own the helper lifecycle —
before this, their `taskkill /IM` calls murdered each other's helper
every few seconds (the real "frozen values" root cause). Readers adopt
the shared bin only; claim retried on each dead feed so the survivor
promotes when the owner exits.

HWiNFO_214 is SINGLE-CLIENT: contended helper instances stall in GPU
enumeration and write a 64KB all-zero bin forever (verified: 3 concurrent
helpers → all zeros; `SensorProbe.exe` debug console stalls at the AMD
`VEN_1002` PCI query). Defenses: zero-bins DO trip staleness (last_hash
recorded on the n==0 early-return — without it the watchdog could never
fire on a never-writing helper), 1.5s settle sleep after `taskkill`
before respawn so the dying helper releases the driver slot, stale bin
deleted on respawn (no flash of dead values), missing-bin rescan
throttled to 2s.

Feed events append to `%APPDATA%\ocydash\sensors.log` (`slog()`) — the
production diagnostic channel for the windowless build.

**VRAM (`src/vram.rs`, since 1.2.0):** dedicated-VRAM usage comes from
DXGI+PDH, NOT HWiNFO — no admin, no driver, no single-client contention,
and the numbers are bit-exact Task Manager's. Lessons burned in:
- `IDXGIAdapter3::QueryVideoMemoryInfo` reports **per-PROCESS** usage
  (verified empirically: 0 bytes in a process with no GPU allocations
  while nvidia-smi showed 4.5 GB used) — useless for system-wide VRAM.
- The system-wide source is the PDH counter
  `\GPU Adapter Memory(*)\Dedicated Usage` (bytes per adapter node) —
  added via `PdhAddEnglishCounterW` so localized Windows builds still
  resolve it. Instances are `luid_0x<hi>_0x<lo>_phys_N`; the right one
  is matched by the adapter LUID from DXGI `GetDesc1`.
- Adapter pick = largest `DedicatedVideoMemory` (discrete card on
  iGPU+dGPU boxes), VendorId 0x1414 (Microsoft Basic Render/RDP) skipped.
  DXGI is used once at startup for identity+total, then released; PDH
  serves every tick. Injection happens in `start_feed`'s publish loop —
  overwrite-on-valid only, so a driver-reload gap keeps the last value.
- windows-sys 0.61 dropped ALL COM interfaces (no Dxgi module at all) —
  the vtables are hand-rolled in vram.rs. Verified against SDK
  10.0.26100: EnumAdapters1=factory slot 12, GetDesc1=adapter slot 10.
  IID_IDXGIAdapter3 is `645967a4-1392-4310-a798-8053ce3e93fd` — the
  `1392-4310` middle is unusual and the internet is full of wrong copies.
- Manifest embedding is gated: build.rs embeds requireAdministrator only
  in release builds (or with `OCYDASH_EMBED_MANIFEST=1`), so `cargo test`
  runs un-elevated (debug test harness has no manifest). Debug binaries
  also skip the manifest — run them from an elevated shell when touching
  sensors/display. `cargo test --release` still hits error 740.
- The .rc version fields are generated from `CARGO_PKG_VERSION` via
  `/D` macros; don't hand-edit numbers into `assets/ocydash.rc`.

**Clock readings (since 1.2.0):** the discovery sweep now includes
TY_CLOCK (6) for CPU/GPU — GPU Core/Memory Clock + CPU core/effective
clocks flow into `clock_list` bin entries (a schema addition the vendor
helper never writes — serde defaults keep the fallback path at zero).
Auto-picks use `pick_prefer` (needle-scoped checked match) because the
native writer marks EVERY discrete-GPU entry `checked` — a bare
checked-first pick would mix up core/memory clocks. VRAM/clock widgets:
GpuVramUsed/Total/Load (Load supports bar mode), CpuClock, GpuCoreClock,
GpuMemClock; clocks expose the CpuClock/GpuClock override categories.

**Bar label modes (since 1.4.0):** memory bars (RamLoad, GpuVramLoad)
can label themselves in real units instead of % — widget fields
`bar_real_value` ("16.3 GB") and `bar_show_total` ("16.3 / 32.0 GB",
gated on the first). Only those two kinds qualify
(`supports_bar_totals`): they are the loads with a meaningful
used/total GB pair — CPU/GPU load ARE the percentage and ignore the
flags even if hand-edited into the JSON. Everything keys off
`Widget::bar_text()` — renderer, editor preview AND the headless
dynamic-frame signature must all use it (never text() for bars), or
a GB-level change that leaves the rounded % identical never triggers
a redraw. serde defaults keep pre-1.4 themes at percentage behavior;
the total checkbox is ui-disabled unless real-value is on.

**Ring gauges (since 1.5.0):** `Widget.bar_shape` (`BarShape::Linear`
default / `Ring`) turns any bar widget into a circular gauge filling
clockwise from 12 o'clock. `draw_ring` in render.rs is per-pixel 2x2
supersampled (curves demand AA — scanline span math can't do it) with
rounded caps riding the ring midline; thickness is fixed at 18% of the
outer radius, and atan2 is evaluated only inside the annulus (~35% of
the bbox) so a pair of rings costs ~2ms on a redraw frame. The center
label is `bar_text()` shrink-to-fit into the inner disc (0.8 chord /
0.5 height caps, 6 iterations of x0.85) — long real/total GB strings
shrink instead of spilling over the ring. Ring center text is drawn
over the BACKGROUND, not the track: light `color` on dark themes, or
it reads as invisible. The editor shape picker (line/ring) sits in the
Progress bar section; `bar_shape` is hashed into the headless dynamic-
frame signature. Rings in a square box render as intended (circle
inscribed by min(w,h)); old binaries ignore the field and fall back
to Linear via serde default — a square linear bar looks broken, so
ship binary+themes together.

**Editor undo + label layout (since 1.7.0):**
- Undo is burst-aware, not mutation-aware: `mark_dirty` is the single
  funnel for EVERY edit (canvas drags fire it per frame), so a burst =
  mutations separated by <700ms of quiet collapses into one undoable
  action. The restore point is `pre_frame_json` — the theme serialized
  in `logic()` before the frame's ui pass mutates anything — pushed only
  at burst open. 64-snapshot cap, cleared on theme load/New (snapshots
  are meaningless across themes). `undo()` bypasses mark_dirty or it
  would itself open a burst. Ctrl+Z is guarded by
  `ctx.memory(focused().is_some())` so egui TextEdit's own in-field
  undo keeps precedence while typing.
- Ring bars whose `bar_text` contains " / " (the real+total form) render
  it STACKED inside the ring — used at full size on top, total at 0.62x
  below — instead of shrinking one long line into the disc. The fit
  loop scales both lines proportionally against 0.8-width/0.66-height
  inner-disc caps. Single-value rings (plain %, real without total)
  keep the old single-line fitted path.
- `bar_show_total` is reused by RamUsed/GpuVramUsed TEXT widgets as
  their "include total" flag (the field is meaningless otherwise on
  non-bar widgets — no schema cost). The inspector surfaces it in the
  per-kind options block next to the clock-seconds checkbox.

**Explicit-save model + live-preview channel (since 1.8.0):** editing
NEVER writes the theme file — only the Save button / Ctrl+S does
(`save_now` is the single commit path). The old debounced autosave was
removed because any accidental drag became permanent within seconds.
Instead, uncommitted edits stream to `%APPDATA%\ocydash	hemes_editing.json` (heartbeat-rewritten every 1.5s while dirty) — the
headless ThemeWatch prefers it over the committed theme file but only
while its mtime is <6s fresh, so a crashed editor's discarded edits can
never resurrect on the panel. Save/discard/Drop/startup all delete the
file. `list_themes` filters any underscore-prefixed stem (system
channels, not themes). Unsaved state is visible as an amber `*` beside
the theme name; closing the window, switching themes, New or a gallery
pick while dirty pops the Save/Don't-save/Cancel dialog (PendingAction)
— close interception re-cancels on EVERY close request while dirty or
a second X click would slip past the dialog. Invariant: dirty_save can
never survive a theme switch, so the fresh `_editing.json` always
belongs to the active theme — no name-matching needed headless-side.

**Gallery is one flat grid (since 1.9.1):** the All/Originals tabs are
gone — every saved theme plus every factory original renders in a
single search-filtered grid. Name collisions are harmless: the saved
copy is the editable file, the original stays a pristine template
(captioned "Original"), and clicking it mints "<name> 2" via
Preset::create's stem-collision loop rather than touching the copy.

**Gallery theme deletion (since 1.9.0):** saved-theme tiles carry a
trash affordance at the bottom-right of the caption row (factory
Originals don't — they are embedded, not files). The currently-open
theme's icon is greyed out — deleting it would leave the editor editing
a ghost that Saving would silently resurrect. Confirmation is modal;
`theme::delete_theme_files` removes every file sharing the theme stem
(the JSON plus whatever localized media Theme::save copied in), never
underscore-prefixed system channels. The gallery stays open across
deletions (cleanup is usually a batch job) but closes on theme open;
tiles are an open-time snapshot so the gallery is rebuilt after each
delete. Tile hit-testing: the delete corner is subtracted from the
tile-wide open click — never rely on egui's hit ordering for
overlapping manual interactions.

**Smart pages (since 1.11.0, src/smart.rs):** a theme can carry multiple
layouts (pages) that the panel flips between by sensor-driven rules.
Home = the root `widgets` vec; `Page`s live in `theme.smart` — serde
default keeps legacy single-layout themes working untouched. Each Rule
has enter/exit thresholds (hysteresis — exit MUST be < enter or the
page would flap) plus on/off seconds (time debounce — a spike must
SUSTAIN before the flip). `Switch` owns all runtime state — timers are
never serialized. Invariants burned into the design:
- `Switch::sync` preserves in-progress timers across cosmetic edits and
  preview heartbeats — reconcile only when a rule actually changed.
- Timers advance only on fresh readings (`STALE` = 5s); a feed gap
  resets evidence rather than counting as load.
- First matching page wins; Home (id 0) is the fallback. `any` = OR
  semantics across the page's rules, default AND.
- `preview_page` (transient, never saved) lets the editor show a page
  without the rule engine agreeing — the headless honors it so the LCD
  matches the editor canvas.
- Undo snapshots serialize the WHOLE theme including pages, so large
  smart documents are total-size-capped (4MB) instead of count-capped.
- `page_copy()` flattens one layout into a plain theme — the gallery's
  editable-copy path.

Verified live naming (9800X3D + RTX 5070 Ti, fw-bundled HWiNFO):
- NVIDIA core clock reading is exactly **"GPU Clock"** — "GPU Core
  Clock" does NOT exist (it's an Intel-ism); siblings are GPU Memory /
  Video / Effective / Crossbar Clock. Auto-pick = suffix match on
  `": GPU Clock"` (pick_gpu_core).
- CPU per-core entries are `Core N Clock (perf #X)`; per-thread
  `Core N T0/T1 Effective Clock` idle in the double digits — useless
  as a panel scalar. Auto-pick = MAX of the non-effective per-core
  clocks; "Average Effective Clock", FCLK/UCLK, "L3 Cache (CCD1)" and
  "Frequency Limit - Global" stay dropdown-only overrides.

**Usage history log (`src/usagelog.rs`, since 1.3.0):** the headless
service appends one CSV row (~100 bytes) per fresh sample, decimated
to 5s, into `%APPDATA%\ocydash\logs\usage-YYYY-MM-DD.csv` — daily
files, 7-day retention by lexicographic filename comparison (pruned
at startup + each midnight rollover). Design intent is zero marginal
cost: every value is already in memory for the LCD feed, so logging
is one format!+append syscall per 5s (~1.7MB/day). Headless-only
hook (the editor runs its own feed — hooking there too would
duplicate rows); alive-only writes, so feed outages show up as CSV
gaps. IO errors are one-shot slog()'d and never affect the loop.
Windows per-process GPU-memory PDH counters are BROKEN on at least
one 9800X3D+5070Ti machine (pid instances report more than the
adapter total — WDDM shared-surface double-counting), which is why
no per-process feature was built on them; GPU-engine-utilization
per-process counters looked sane in the same probe.

**Editor/product features (since 1.12.0):**
- **Usage widgets + page:** `HistorySparkline` / `HistoryMinMax` widget
  kinds render the CSV log (`history_stats` / `history_series`), with a
  Usage dialog (15m/1h/6h/24h stats + previews) and CSV export. The
  headless dynamic signature also hashes `usagelog::revision()` so new log
  rows trigger a redraw even when sensor text is unchanged.
- **Richer smart conditions:** `Metric` adds `CpuAvg60` (1-min CPU average
  from the usage log), `TimeWindow { from, to }` (wraps midnight),
  `ForegroundApp { process }` (case-insensitive exe substring),
  `AcPower` and `Battery`. Boolean-style metrics evaluate to 100/0;
  numeric metrics keep enter/exit hysteresis. `Rule::normalize` +
  `Rule::suggest_exit`; the Smart Pages dialog simulates all inputs and
  the editor top bar has an Auto/Pin active-page control.
- **Protocol settings & test frame (file IPC, editor never opens COM3):**
  `device_cmd.rs` persists `%APPDATA%\ocydash\device.json` (brightness
  `0x03`, motion-off `0x14` `[enabled, seconds]`, live timeout `0x15`
  `[enabled, seconds]`, RT play timeout `0x26` `[seconds]`, motor `0x25`
  `[0/1]` explicit-only). Editor writes `_device_cmd.json` (wall-clock
  nonce; headless accepts only fresh increasing batches) and
  `_testframe.jpg` (one-shot JPEG consumed once); headless writes
  `_service.json` heartbeat every 2s (editor gates Apply/Restart/Test on a
  <4s heartbeat). Serial handshake applies persisted settings on connect.
  Ocypus defaults from `main/_replace_Ocypus_Display`: `0x14`/`0x15`
  `[1,250]`, `0x26` `[5]`.
- **Theme packs (`.ocydash`):** `pack.rs` store-only ZIP of `theme.json` +
  optional `media/<file>` + `manifest.json` (format 1, per-entry size +
  CRC32). Export embeds localized background media (`user_owned_source`);
  import verifies ZIP + manifest CRCs and re-runs `Theme::parse` sanitize.
  Imported files land in the themes dir; dirty editor routes through the
  unsaved-changes dialog.
- **Editor UX:** multi-selection (`Vec<u32>`, primary = last; Ctrl/Shift
  click), group drag/nudge (arrows 1px, Shift 10px), 8px grid snap toggle
  + overlay (persisted in `ui.json`), Ctrl+D duplicate, Ctrl+C/V internal
  clipboard, Delete/Backspace, layer raise/lower buttons, and a manual
  sensor picker showing names with live values.
- **Arabic UI (`i18n.rs`):** English/Arabic toggle persisted in
  `%APPDATA%\ocydash\ui.json`; `tr()` shapes Arabic runs into presentation
  forms and reorders mixed Arabic/Latin text for egui's LTR-only
  rasterizer (the LCD itself still uses cosmic-text shaping).

## Build / run

```sh
cargo run --example make-icon      # first time: generates assets/ocydash.ico
cargo build --release
target\release\ocydash.exe            # headless tray service (default)
target\release\ocydash.exe --editor   # eframe layout editor
target\release\ocydash.exe --port COM3
```

## Tray / headless architecture

Two modes of one binary — winit can only create one EventLoop per process,
so the editor is a *separate process* spawned by the tray menu; closing it
frees all GUI memory while the service keeps streaming:

```
ocydash.exe (headless, ~27MB RSS)
  main thread: tray (tray-icon crate) + win32 PeekMessage pump +
               render tick (~15fps / video fps) + theme hot-reload (700ms)
  engine thread: COM3 serial (handshake, latest-frame slot, keepalive)
  sensor thread: %TEMP%\Ocypus*.bin → SysSample
ocydash.exe --editor (~95MB RSS while open)
  eframe window; engine=None — edits + saves theme JSON only;
  headless picks it up via mtime watch (theme file = IPC channel)
```

- `src/headless.rs`  tray icon (Open Editor/Exit), msg pump, render loop,
  theme hot-reload watcher, single-instance mutex (Local\OcyDashHeadless)
- `src/main.rs`      mode dispatch (--editor → eframe, else headless)
- `src/app.rs`       editor UI (Option<EngineHandle> — None in editor mode),
  top bar: themes/save/new/open-folder/rotate + right-aligned
  "Run on startup" checkbox (cached task state, not polled)
- `src/theme.rs`     Theme/Widget/Background model + JSON save/load +
  last_theme_path()/write_last_theme() in %APPDATA%\ocydash\themes\
  (one-time migrate of the old %APPDATA%\ocypus-display dir).
  Theme::save() localizes background media: copies the file into the
  themes dir as <theme>.<ext>, rewrites the stored path, and deletes
  stale <theme>.* media (type switch / background removed).
  THEME SWITCHING: the dropdown pick must write_last_theme()
  IMMEDIATELY (since 1.4.1) — the headless watcher polls _last.json
  and nothing else wrote it except editor Drop, so the panel only
  ever switched when the editor window closed.
- `src/sensors.rs`   SysSample also carries per-category
  Vec<(name,value)> lists (cpu/gpu temps, loads, powers, fans, ram).
  Widget.sensor_idx: 0 = auto heuristic, n>0 = list entry n-1 —
  resolved via SysSample::override_value(); the Inspector shows a
  ComboBox for any WidgetKind::sensor_cat() != None.
- `src/startup.rs`   Task Scheduler logon task `OcyDash` — registered by
  running register-startup.ps1 (include_str!) through system32 powershell
  with OCYDASH_EXECUTABLE env. The script uses the scheduled-task COM API:
  New-ScheduledTaskTrigger -AtLogOn -User <user> + Interactive/Highest
  principal + RestartCount 3/1min — the ONLY silent autostart for an
  elevated app; Windows ignores HKCU Run entries that would trigger UAC.
  Interactive pinning matters: non-interactive tasks resolve TEMP to a
  system dir and the sensor feed dies (frozen at boot). The older
  schtasks /ru+/it CLI form was replaced because it could not express
  the restart policy.
  Legacy Run value is cleaned up on toggle; uninstaller deletes the task.
- `src/icon.rs`      shared green-disc artwork (tray, window icon, .ico)
- `build.rs`         embed-resource → assets/ocydash.rc embeds the app icon,
  VERSIONINFO + requireAdministrator manifest (assets/ocydash.manifest);
  auto-finds Windows SDK rc.exe if off PATH
- `installer/ocydash.nsi`  NSIS → dist/OcyDash-Setup-<ver>.exe; installs to
  %ProgramFiles%\OcyDash, Start Menu (OcyDash + OcyDash Editor + Uninstall)
  + Desktop shortcuts, Add/Remove entry, removes the Run key on uninstall
  only if it points at this install; bundles vendor/ffmpeg/ffmpeg.exe
  when present
- `src/render.rs`    cosmic-text shaping (Arabic/RTL/ligatures, curated
  fontdb::Source::File list — lazy, ~0MB until used) → RGBA →
  rotate_rgba() → JPEG (auto-q under 80KB)
- `src/background.rs` Color / image / GIF (≤3MB predecoded; larger GIFs
  stream via ffmpeg like video) / video (ffmpeg pipe → 8-frame ring)
- `src/display.rs`   serial engine (unchanged)
- `src/sensors.rs`   sensor feed (unchanged)
- `src/protocol.rs`  wire codec (unchanged)

## egui 0.37 notes

- `App::logic(ctx, frame)` = non-painting tick; `App::ui(ui, frame)` = paint.
- Panels: `egui::Panel::top/left/right/bottom(id).frame(...).show(ui, ..)`;
  `Button::selectable`, `Label::halign/truncate`, `Panel::exact_size`.
- Left sidebar is LOCKED (`exact_size(250).resizable(false)`): never size
  children from `available_width()` inside a resizable panel — it feedback-
  grows the panel and squeezes the canvas away.
- Preview is always unrotated; `theme.rotation` only applies to bytes
  going to the device.

Measured: headless ≈27MB RSS / ~0% CPU (was ~23MB CLI, ~86-158MB GUI).
Editor ≈95MB while open, freed entirely on close.

Data flow (headless): sensor sample + theme → renderer.draw → rotate →
JPEG q≤80KB → `EngineHandle.push_frame` (latest-wins slot) → engine writes
`[u32 len][jpeg][u16 sum]` to COM3.

## USBPcap status

Wireshark 4.6.9 + USBPcap 1.5.4 installed, but USBPcap's filter is not
attached to root hubs (needs admin `pnputil` or reboot). Protocol was
validated directly at the serial layer instead (identical payload bytes).
