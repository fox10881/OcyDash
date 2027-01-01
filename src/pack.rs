//! Portable `.ocydash` theme packs: a store-only ZIP containing
//! `theme.json`, optional `media/<file>` and a checksum `manifest.json`.
//! Imports verify ZIP CRCs + manifest checksums, then still run the theme
//! through the normal sanitize/validation path.

use crate::theme::{Background, Theme, Widget, sanitize, user_owned_source, write_document};
use crate::render::skins;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MANIFEST_FORMAT: u32 = 1;
const MAX_ENTRIES: usize = 256;
const MAX_ENTRY: usize = 64 * 1024 * 1024;
const MAX_TOTAL: usize = 128 * 1024 * 1024;

// ---------- checksum ----------

fn crc_table() -> &'static [u32; 256] {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
            *slot = c;
        }
        t
    })
}

pub fn crc32(data: &[u8]) -> u32 {
    let t = crc_table();
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

// ---------- minimal store-only ZIP ----------

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub fn zip_store(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    if entries.len() > MAX_ENTRIES {
        return Err("too many pack entries".into());
    }
    let mut total = 0usize;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        if name.is_empty() || name.len() > 512 || name.contains('\\') {
            return Err("invalid entry name".into());
        }
        if data.len() > MAX_ENTRY {
            return Err("pack entry too large".into());
        }
        total += data.len();
        if total > MAX_TOTAL {
            return Err("pack too large".into());
        }
        let crc = crc32(data);
        let offset = out.len() as u32;
        let name_b = name.as_bytes();
        // local header
        put_u32(&mut out, 0x0403_4b50);
        put_u16(&mut out, 20); // version needed
        put_u16(&mut out, 0x0800); // UTF-8 names
        put_u16(&mut out, 0); // store
        put_u16(&mut out, 0); // time
        put_u16(&mut out, 0x0021); // date 1980-01-01
        put_u32(&mut out, crc);
        put_u32(&mut out, data.len() as u32);
        put_u32(&mut out, data.len() as u32);
        put_u16(&mut out, name_b.len() as u16);
        put_u16(&mut out, 0); // extra len
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);
        // central header
        put_u32(&mut central, 0x0201_4b50);
        put_u16(&mut central, 20); // made by
        put_u16(&mut central, 20); // needed
        put_u16(&mut central, 0x0800);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0x0021);
        put_u32(&mut central, crc);
        put_u32(&mut central, data.len() as u32);
        put_u32(&mut central, data.len() as u32);
        put_u16(&mut central, name_b.len() as u16);
        put_u16(&mut central, 0); // extra
        put_u16(&mut central, 0); // comment
        put_u16(&mut central, 0); // disk
        put_u16(&mut central, 0); // internal attrs
        put_u32(&mut central, 0); // external attrs
        put_u32(&mut central, offset);
        central.extend_from_slice(name_b);
    }
    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);
    put_u32(&mut out, 0x0605_4b50);
    put_u16(&mut out, 0);
    put_u16(&mut out, 0);
    put_u16(&mut out, entries.len() as u16);
    put_u16(&mut out, entries.len() as u16);
    put_u32(&mut out, cd_size);
    put_u32(&mut out, cd_offset);
    put_u16(&mut out, 0);
    Ok(out)
}

fn rd_u16(d: &[u8], at: usize) -> Option<u16> {
    let b = d.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}
fn rd_u32(d: &[u8], at: usize) -> Option<u32> {
    let b = d.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn zip_read(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    if data.len() < 22 {
        return Err("not a zip archive".into());
    }
    // find EOCD (scan backwards; comment length must match the tail)
    let min = data.len().saturating_sub(22 + 0xFFFF);
    let mut eocd = None;
    let mut i = data.len() - 22;
    loop {
        if data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            let comment = rd_u16(data, i + 20).unwrap_or(0) as usize;
            if i + 22 + comment == data.len() {
                eocd = Some(i);
                break;
            }
        }
        if i == min {
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or("zip directory not found")?;
    let count = rd_u16(data, eocd + 10).ok_or("bad zip")? as usize;
    let cd_size = rd_u32(data, eocd + 12).ok_or("bad zip")? as usize;
    let cd_off = rd_u32(data, eocd + 16).ok_or("bad zip")? as usize;
    if count > MAX_ENTRIES || cd_off.checked_add(cd_size).is_none_or(|e| e > data.len()) {
        return Err("invalid zip directory".into());
    }
    let mut pos = cd_off;
    let mut out = Vec::with_capacity(count);
    let mut total = 0usize;
    for _ in 0..count {
        if rd_u32(data, pos) != Some(0x0201_4b50) {
            return Err("bad central directory entry".into());
        }
        let flags = rd_u16(data, pos + 8).ok_or("bad zip")?;
        let method = rd_u16(data, pos + 10).ok_or("bad zip")?;
        if flags & 1 != 0 || method != 0 {
            return Err("encrypted or compressed entries are not supported".into());
        }
        let crc = rd_u32(data, pos + 16).ok_or("bad zip")?;
        let comp = rd_u32(data, pos + 20).ok_or("bad zip")? as usize;
        let uncomp = rd_u32(data, pos + 24).ok_or("bad zip")? as usize;
        let nlen = rd_u16(data, pos + 28).ok_or("bad zip")? as usize;
        let xlen = rd_u16(data, pos + 30).ok_or("bad zip")? as usize;
        let clen = rd_u16(data, pos + 32).ok_or("bad zip")? as usize;
        let local = rd_u32(data, pos + 42).ok_or("bad zip")? as usize;
        let name_b = data
            .get(pos + 46..pos + 46 + nlen)
            .ok_or("truncated zip name")?;
        let name = std::str::from_utf8(name_b)
            .map_err(|_| "invalid entry name encoding")?
            .to_string();
        pos = pos
            .checked_add(46 + nlen + xlen + clen)
            .filter(|p| *p <= cd_off + cd_size)
            .ok_or("truncated zip directory")?;
        if name.is_empty() || name.len() > 512 || name.contains('\\') || comp != uncomp {
            return Err("invalid zip entry".into());
        }
        if uncomp > MAX_ENTRY {
            return Err("pack entry too large".into());
        }
        total += uncomp;
        if total > MAX_TOTAL {
            return Err("pack too large".into());
        }
        if rd_u32(data, local) != Some(0x0403_4b50) {
            return Err("bad local file header".into());
        }
        let lnlen = rd_u16(data, local + 26).ok_or("bad zip")? as usize;
        let lxlen = rd_u16(data, local + 28).ok_or("bad zip")? as usize;
        let start = local
            .checked_add(30 + lnlen + lxlen)
            .ok_or("bad zip")?;
        let body = data
            .get(start..start + comp)
            .ok_or("truncated zip entry")?;
        if crc32(body) != crc {
            return Err(format!("checksum mismatch for {name}"));
        }
        out.push((name, body.to_vec()));
    }
    Ok(out)
}

// ---------- pack manifest ----------

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: u32,
    app: String,
    entries: Vec<ManifestEntry>,
}

#[derive(Serialize, Deserialize)]
struct ManifestEntry {
    name: String,
    size: u64,
    crc32: u32,
}

fn safe_media_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 128 || name == "." || name == ".." {
        return None;
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return None;
    }
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(['.', ' ']).to_string();
    if trimmed.is_empty() || !trimmed.contains('.') {
        Some(format!("{trimmed}.bin"))
    } else {
        Some(trimmed)
    }
}

/// Export `theme` as a single `.ocydash` file. Local background media is
/// embedded under `media/<file>` and the JSON path is made pack-relative.
pub fn export_pack(theme: &Theme, dest: &Path) -> Result<(), String> {
    export_from(theme, dest, &skins::root())
}

fn styled_widgets(theme: &mut Theme) -> impl Iterator<Item = &mut Widget> {
    theme.widgets.iter_mut().chain(theme.smart.iter_mut().flat_map(|s| &mut s.pages)
        .flat_map(|p| &mut p.widgets)).filter(|w| !w.sensor_theme.is_empty())
}

fn skin_entry(w: &Widget) -> Result<String, String> {
    if !skins::valid_name(&w.sensor_theme) { return Err("Invalid sensor theme name".into()); }
    Ok(format!("skins/{}/{}.json", skins::folder(&w.kind), w.sensor_theme))
}

fn export_from(theme: &Theme, dest: &Path, root: &Path) -> Result<(), String> {
    if theme.smart.as_ref().is_some_and(|s| !s.valid()) {
        return Err("Invalid smart rules or page references".into());
    }
    let mut export = theme.clone();
    export.preview_page = None;
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for w in styled_widgets(&mut export) {
        let key = skin_entry(w)?;
        if entries.iter().any(|(name, _)| *name == key) { continue; }
        if entries.len() >= MAX_ENTRIES - 3 { return Err("Too many sensor themes".into()); }
        let file = skins::path(root, w).ok_or("Invalid sensor theme")?;
        let bytes = skins::read(&file).map_err(|e| format!("{key}: {e}"))?;
        skins::parse(&bytes).map_err(|e| format!("{key}: {e}"))?;
        entries.push((key, bytes));
    }
    let mut media_entry: Option<(String, Vec<u8>)> = None;
    let bg_path = match &export.background {
        Background::Image { path } | Background::Video { path, .. } => Some(path.clone()),
        Background::Color { .. } => None,
    };
    if let Some(path) = bg_path {
        let src = PathBuf::from(&path);
        let file_name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .and_then(|n| safe_media_name(&n))
            .ok_or("Background media has no usable file name")?;
        if !user_owned_source(&src) {
            return Err("Background media is outside your user folder and cannot be packed".into());
        }
        let bytes = fs::read(&src).map_err(|e| format!("Background media unreadable: {e}"))?;
        if bytes.len() > MAX_ENTRY {
            return Err("Background media is too large for a pack".into());
        }
        let entry_name = format!("media/{file_name}");
        let rel = entry_name.clone();
        match &mut export.background {
            Background::Image { path } | Background::Video { path, .. } => *path = rel,
            Background::Color { .. } => {}
        }
        media_entry = Some((entry_name, bytes));
    }
    let theme_json = serde_json::to_vec_pretty(&export).map_err(|e| e.to_string())?;
    if theme_json.len() > 2 * 1024 * 1024 {
        return Err("Theme exceeds the 2 MiB file limit".into());
    }
    entries.push(("theme.json".into(), theme_json));
    if let Some(media) = media_entry {
        entries.push(media);
    }
    let manifest = Manifest {
        format: MANIFEST_FORMAT,
        app: format!("OcyDash {}", env!("CARGO_PKG_VERSION")),
        entries: entries
            .iter()
            .map(|(name, data)| ManifestEntry {
                name: name.clone(),
                size: data.len() as u64,
                crc32: crc32(data),
            })
            .collect(),
    };
    let manifest_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    entries.push(("manifest.json".into(), manifest_bytes));
    let zip = zip_store(&entries)?;
    write_document(dest, &zip).map_err(|e| format!("Cannot write pack: {e}"))
}

fn unique_name_in(dir: &Path, base: &str) -> String {
    let used: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
                .then(|| p.file_stem().map(|s| s.to_string_lossy().to_lowercase()))
                .flatten()
        })
        .collect();
    let mut name = sanitize(base);
    if name.trim().is_empty() || name.starts_with('_') {
        name.insert_str(0, "Theme ");
    }
    let mut candidate = name.clone();
    let mut n = 2;
    while used.contains(&candidate.to_lowercase()) {
        candidate = format!("{name} {n}");
        n += 1;
    }
    candidate
}

/// Import a `.ocydash` pack into `themes_dir` (which must be absolute).
/// Verifies the ZIP CRCs and manifest checksums, writes localized media,
/// then runs the normal theme sanitize/validation path.
pub fn import_pack(bytes: &[u8], themes_dir: &Path) -> Result<Theme, String> {
    let raw = zip_read(bytes)?;
    let mut map: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (name, data) in raw {
        if map.insert(name.clone(), data).is_some() {
            return Err(format!("duplicate pack entry {name}"));
        }
    }
    let manifest_bytes = map
        .remove("manifest.json")
        .ok_or("Pack is missing manifest.json")?;
    let manifest: Manifest =
        serde_json::from_slice(&manifest_bytes).map_err(|_| "Invalid pack manifest")?;
    if manifest.format != MANIFEST_FORMAT || manifest.app.trim().is_empty() {
        return Err("Unsupported pack format".into());
    }
    // Every non-manifest entry must be listed, and every listed entry must
    // match size + checksum.
    if manifest.entries.len() != map.len() {
        return Err("Pack contents do not match its manifest".into());
    }
    for e in &manifest.entries {
        let data = map
            .get(&e.name)
            .ok_or_else(|| format!("Missing pack entry {}", e.name))?;
        if data.len() as u64 != e.size || crc32(data) != e.crc32 {
            return Err(format!("Checksum mismatch for {}", e.name));
        }
    }
    let theme_bytes = map
        .remove("theme.json")
        .ok_or("Pack is missing theme.json")?;
    let mut theme: Theme =
        serde_json::from_slice(&theme_bytes).map_err(|_| "Invalid theme JSON in pack")?;
    if theme.smart.as_ref().is_some_and(|s| !s.valid()) {
        return Err("Invalid smart rules or page references".into());
    }
    fs::create_dir_all(themes_dir).map_err(|e| format!("Cannot create themes folder: {e}"))?;
    let name = unique_name_in(themes_dir, &theme.name);
    let stem = sanitize(&name);
    theme.name = name;
    // Resolve embedded media before sanitize.
    let rel_media = match &theme.background {
        Background::Image { path } | Background::Video { path, .. } => {
            path.strip_prefix("media/").map(|s| s.to_string())
        }
        Background::Color { .. } => None,
    };
    if let Some(file) = rel_media {
        if file.contains(['/', '\\']) || file == "." || file == ".." {
            return Err("Unsafe media path in pack".into());
        }
        let entry_name = format!("media/{file}");
        let data = map
            .get(&entry_name)
            .ok_or("Pack background media is missing")?;
        let ext = Path::new(&file)
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "bin".into());
        let dst = themes_dir.join(format!("{stem}.{ext}"));
        let abs = std::path::absolute(&dst).unwrap_or(dst);
        write_document(&abs, data).map_err(|e| format!("Cannot write background media: {e}"))?;
        let abs_s = abs.to_string_lossy().into_owned();
        match &mut theme.background {
            Background::Image { path } | Background::Video { path, .. } => *path = abs_s,
            Background::Color { .. } => {}
        }
    }
    // Validate every referenced design before installing any. Only construct
    // local paths from validated widget names, never from ZIP member paths.
    let root = themes_dir.with_file_name("SensorThemes");
    let mut installed = BTreeMap::<String, String>::new();
    for w in styled_widgets(&mut theme) {
        let key = skin_entry(w)?;
        if !installed.contains_key(&key) {
            skins::parse(map.get(&key).ok_or_else(|| format!("Missing {key}"))?)?;
            installed.insert(key, String::new());
        }
    }
    for w in styled_widgets(&mut theme) {
        let key = skin_entry(w)?;
        let name = installed.get_mut(&key).unwrap();
        if name.is_empty() {
            let bytes = &map[&key];
            let dir = root.join(skins::folder(&w.kind));
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            for i in 1..=256 {
                let candidate = if i == 1 { w.sensor_theme.clone() } else {
                    let base: String = w.sensor_theme.chars().scan(0, |n,c| {
                        *n += c.len_utf8(); (*n <= 115).then_some(c)
                    }).collect();
                    format!("{base} {i}")
                };
                let dst = dir.join(format!("{candidate}.json"));
                match fs::File::create_new(&dst) {
                    Ok(mut f) => {
                        use std::io::Write;
                        f.write_all(bytes).map_err(|e| e.to_string())?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        if skins::read(&dst).ok().as_ref() != Some(bytes) { continue; }
                    }
                    Err(e) => return Err(e.to_string()),
                }
                *name = candidate;
                break;
            }
            if name.is_empty() { return Err("Too many sensor theme name collisions".into()); }
        }
        w.sensor_theme.clone_from(name);
    }
    // Run the exact same validation + sanitize as loading from disk.
    let json = serde_json::to_string_pretty(&theme).map_err(|e| e.to_string())?;
    let parsed = Theme::parse(&json, false).ok_or("Theme failed validation")?;
    let json = serde_json::to_vec_pretty(&parsed).map_err(|e| e.to_string())?;
    if json.len() > 2 * 1024 * 1024 {
        return Err("Theme exceeds the 2 MiB file limit".into());
    }
    let target = themes_dir.join(format!("{stem}.json"));
    write_document(&target, &json).map_err(|e| format!("Cannot save imported theme: {e}"))?;
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, Widget, WidgetKind};

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "ocydash-pack-{tag}-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_micros()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn zip_roundtrip_and_crc_rejection() {
        let entries = vec![
            ("theme.json".to_string(), b"{}".to_vec()),
            ("media/pic.png".to_string(), vec![1, 2, 3, 4, 5]),
        ];
        let mut zip = zip_store(&entries).unwrap();
        let out = zip_read(&zip).unwrap();
        assert_eq!(out, entries);
        // corrupt one data byte → CRC mismatch
        let pos = zip.windows(5).position(|w| w == [1, 2, 3, 4, 5]).unwrap();
        zip[pos + 2] = 9;
        assert!(zip_read(&zip).is_err());
    }

    #[test]
    fn pack_roundtrip_without_media_renames_collision() {
        let dir = temp_dir("plain");
        let themes = dir.join("themes");
        fs::create_dir_all(&themes).unwrap();
        let mut t = Theme::default();
        t.name = "Demo".into();
        let w = Widget::new(7, WidgetKind::CpuLoad);
        t.widgets.push(w);
        let pack = dir.join("demo.ocydash");
        export_pack(&t, &pack).unwrap();
        let bytes = fs::read(&pack).unwrap();
        let first = import_pack(&bytes, &themes).unwrap();
        assert_eq!(first.name, "Demo");
        assert!(themes.join("Demo.json").exists());
        assert_eq!(first.widgets.len(), 2);
        let second = import_pack(&bytes, &themes).unwrap();
        assert_eq!(second.name, "Demo 2");
        assert!(themes.join("Demo 2.json").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn sensor_pack_preserves_local_edits_and_reuses_imports() {
        let dir = temp_dir("skins");
        let root = dir.join("SensorThemes");
        let mut t = Theme::default();
        let mut w = Widget::new(7, WidgetKind::CpuTemp);
        w.sensor_theme = "Custom".into();
        let path = skins::path(&root, &w).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let art = include_bytes!("../assets/skins/gt.json");
        fs::write(&path, art).unwrap();
        t.widgets = vec![w];
        let dest = dir.join("demo.ocydash");
        export_from(&t, &dest, &root).unwrap();
        fs::write(&path, "local").unwrap();
        for _ in 0..2 {
            let imported = import_pack(&fs::read(&dest).unwrap(), &dir.join("themes")).unwrap();
            let item = &imported.widgets[0];
            assert_eq!(item.sensor_theme, "Custom 2");
            assert_eq!(fs::read(skins::path(&root, item).unwrap()).unwrap(), art);
            assert_eq!(fs::read(&path).unwrap(), b"local");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pack_roundtrip_embeds_and_restores_media() {
        let dir = temp_dir("media");
        let themes = dir.join("themes");
        let src = dir.join("src");
        fs::create_dir_all(&themes).unwrap();
        fs::create_dir_all(&src).unwrap();
        let media = src.join("wall paper.png");
        fs::write(&media, b"PNG-DATA-123").unwrap();
        let mut t = Theme {
            name: "With Media".into(),
            background: Background::Image {
                path: media.to_string_lossy().into_owned(),
            },
            ..Default::default()
        };
        t.name = "With Media".into();
        if t.widgets.is_empty() {
            t.widgets.push(Widget::new(1, WidgetKind::Clock));
        }
        let pack = dir.join("media.ocydash");
        export_pack(&t, &pack).unwrap();
        let bytes = fs::read(&pack).unwrap();
        assert!(bytes.windows(11).any(|w| w == b"PNG-DATA-12"));
        let imported = import_pack(&bytes, &themes).unwrap();
        let p = match &imported.background {
            Background::Image { path } => PathBuf::from(path),
            _ => panic!("media background lost"),
        };
        assert!(p.is_absolute(), "{p:?}");
        assert_eq!(fs::read(&p).unwrap(), b"PNG-DATA-123");
        assert!(p.file_name().unwrap().to_string_lossy().starts_with("With Media"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tampered_pack_is_rejected() {
        let dir = temp_dir("tamper");
        let themes = dir.join("themes");
        fs::create_dir_all(&themes).unwrap();
        let mut t = Theme::default();
        t.name = "T".into();
        let pack = dir.join("t.ocydash");
        export_pack(&t, &pack).unwrap();
        let mut bytes = fs::read(&pack).unwrap();
        // flip a byte in theme.json body → CRC in local zip entry fails
        let pos = bytes.windows(7).position(|w| w == b"\"widget").unwrap_or(40);
        let idx = pos.min(bytes.len() - 30);
        bytes[idx] ^= 0x01;
        assert!(import_pack(&bytes, &themes).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn hostile_media_path_is_rejected_by_export_and_pack_relative_paths_sanitized() {
        let dir = temp_dir("hostile");
        let themes = dir.join("themes");
        fs::create_dir_all(&themes).unwrap();
        let t = Theme {
            name: "Bad".into(),
            background: Background::Image {
                path: "C:\\Windows\\win.ini".into(),
            },
            ..Default::default()
        };
        let pack = dir.join("bad.ocydash");
        assert!(export_pack(&t, &pack).is_err());

        // Hand-crafted pack referencing a missing media entry must fail too.
        let theme_json = serde_json::to_vec(&serde_json::json!({
            "name": "Bad",
            "background": {"type":"image","path":"media/missing.png"},
            "widgets": []
        }))
        .unwrap();
        let manifest = serde_json::to_vec(&serde_json::json!({
            "format": 1, "app": "test",
            "entries": [{"name":"theme.json","size": theme_json.len(),"crc32": crc32(&theme_json)}]
        }))
        .unwrap();
        let zip = zip_store(&[
            ("theme.json".into(), theme_json),
            ("manifest.json".into(), manifest),
        ])
        .unwrap();
        assert!(import_pack(&zip, &themes).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
