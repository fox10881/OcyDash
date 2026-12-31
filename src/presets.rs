//! Read-only gallery originals. Only the selected design is extracted.
use crate::theme::{Background, Theme};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub struct Preset {
    pub name: &'static str,
    pub preview: &'static [u8],
    json: &'static str,
    art: &'static [u8],
}

macro_rules! preset {
    ($name:literal) => {
        Preset {
            name: $name,
            preview: include_bytes!(concat!("../assets/themes/", $name, ".jpg")),
            json: include_str!(concat!("../assets/themes/", $name, ".json")),
            art: include_bytes!(concat!("../assets/themes/", $name, ".png")),
        }
    };
}

pub const GALLERY: &[Preset] = &[
    preset!("Nafud"),
    preset!("Ronin"),
    preset!("Midnight"),
    preset!("Helix"),
    preset!("Orbit"),
    preset!("Apex"),
];

impl Preset {
    pub fn create(&self, dir: &Path, rotation: u16) -> io::Result<PathBuf> {
        let mut theme: Theme = serde_json::from_str(self.json)?;
        // Saving a theme later cleans up same-stem media, so avoid collisions
        // with *any* existing extension, including orphaned videos.
        let stems: Vec<_> = fs::read_dir(dir)?
            .map(|entry| {
                let path = entry?.path();
                Ok(path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned())
            })
            .collect::<io::Result<_>>()?;
        let mut copy = 1;
        while stems
            .iter()
            .any(|stem| stem.eq_ignore_ascii_case(&theme.name))
        {
            copy += 1;
            theme.name = format!("{} {copy}", self.name);
        }
        // Portrait layouts cannot preserve a 4:3 composition.
        theme.rotation = if rotation == 180 { 180 } else { 0 };
        let image = dir.join(format!("{}.png", theme.name));
        let file = dir.join(format!("{}.json", theme.name));
        theme.background = Background::Image {
            path: image.to_string_lossy().into_owned(),
        };
        let json = serde_json::to_vec_pretty(&theme)?;
        fs::File::create_new(&image)?.write_all(self.art)?;
        fs::File::create_new(&file)?.write_all(&json)?;
        Ok(file)
    }
}
