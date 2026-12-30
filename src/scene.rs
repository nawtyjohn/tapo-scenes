//! Scenes: what a bulb was doing, how to replay it, and how it is kept on disk.
//!
//! Nothing here talks to a bulb or to Windows Credential Manager.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tapo::requests::{BRIGHTNESS_RANGE, COLOR_TEMPERATURE_RANGE, HUE_RANGE, SATURATION_RANGE};

const EXTENSION: &str = "json";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct BulbState {
    pub device_id: String,
    pub name: String,
    pub on: bool,
    pub brightness: u8,
    pub hue: Option<u16>,
    pub saturation: Option<u16>,
    pub color_temp: u16,
}

/// What has to be sent to a bulb to reproduce a [`BulbState`].
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Off,
    HueSaturation {
        brightness: u8,
        hue: u16,
        saturation: u8,
    },
    White {
        brightness: u8,
        kelvin: u16,
    },
}

impl BulbState {
    /// Fails if the bulb would reject the state, so it cannot be replayed.
    pub fn command(&self) -> Result<Command> {
        if !self.on {
            return Ok(Command::Off);
        }
        let brightness = self.brightness;
        if !BRIGHTNESS_RANGE.contains(&brightness) {
            bail!("brightness {brightness}% is outside {BRIGHTNESS_RANGE:?}");
        }
        match (self.color_temp, self.hue, self.saturation) {
            (0, Some(hue), Some(saturation)) => {
                let valid = u8::try_from(saturation)
                    .ok()
                    .filter(|s| SATURATION_RANGE.contains(s));
                let Some(saturation) = valid else {
                    bail!("saturation {saturation}% is outside {SATURATION_RANGE:?}");
                };
                if !HUE_RANGE.contains(&hue) {
                    bail!("hue {hue} is outside {HUE_RANGE:?}");
                }
                Ok(Command::HueSaturation {
                    brightness,
                    hue,
                    saturation,
                })
            }
            (kelvin, _, _) => {
                if !COLOR_TEMPERATURE_RANGE.contains(&kelvin) {
                    bail!("white {kelvin}K is outside {COLOR_TEMPERATURE_RANGE:?}");
                }
                Ok(Command::White { brightness, kelvin })
            }
        }
    }

    pub fn describe(&self) -> String {
        if !self.on {
            return "off".into();
        }
        let colour = match (self.color_temp, self.hue, self.saturation) {
            (0, Some(h), Some(s)) => format!("hue {h}, saturation {s}%"),
            (k, _, _) => format!("white {k}K"),
        };
        format!("on, {}%, {colour}", self.brightness)
    }
}

/// True if there are no filters, or the bulb name contains one of them (ignoring case).
pub fn name_matches(name: &str, filters: &[String]) -> bool {
    let name = name.to_lowercase();
    filters.is_empty() || filters.iter().any(|f| name.contains(&f.to_lowercase()))
}

/// The file that holds scene `name` in `dir`.
pub fn path(dir: &Path, name: &str) -> Result<PathBuf> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("Scene names can use letters, numbers, - and _ only.");
    }
    Ok(dir.join(format!("{}.{EXTENSION}", name.to_lowercase())))
}

/// Returns `None` if there is no file at `path`.
pub fn load(path: &Path) -> Result<Option<Vec<BulbState>>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(e).with_context(|| format!("could not read {}", path.display()));
        }
    };
    serde_json::from_str(&text)
        .map(Some)
        .with_context(|| format!("{} is not a valid scene file", path.display()))
}

pub fn store(path: &Path, states: &[BulbState]) -> Result<()> {
    let text = serde_json::to_string_pretty(states)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    }
    fs::write(path, text).with_context(|| format!("could not write {}", path.display()))
}

/// The names of the scenes in `dir`, sorted. A missing folder holds none.
pub fn names(dir: &Path) -> Result<Vec<String>> {
    let context = || format!("could not list {}", dir.display());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(context),
    };
    let mut names = Vec::new();
    for entry in entries {
        let path = entry.with_context(context)?.path();
        let is_scene = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
        if let Some(name) = path.file_stem().filter(|_| is_scene) {
            names.push(name.to_string_lossy().into_owned());
        }
    }
    names.sort();
    Ok(names)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A folder of its own under the system temporary folder, removed on drop.
    pub(crate) struct TempDir(pub PathBuf);

    impl TempDir {
        pub(crate) fn new(label: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("tapo-scenes-test-{}-{label}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub(crate) fn bulb(id: &str, name: &str) -> BulbState {
        BulbState {
            device_id: id.into(),
            name: name.into(),
            on: true,
            brightness: 50,
            hue: Some(0),
            saturation: Some(0),
            color_temp: 2700,
        }
    }

    fn coloured(hue: u16, saturation: u16) -> BulbState {
        BulbState {
            hue: Some(hue),
            saturation: Some(saturation),
            color_temp: 0,
            ..bulb("A", "Hall")
        }
    }

    #[test]
    fn off_bulb_is_only_switched_off() {
        let state = BulbState {
            on: false,
            brightness: 0,
            color_temp: 0,
            ..bulb("A", "Hall")
        };
        assert_eq!(state.command().unwrap(), Command::Off);
    }

    #[test]
    fn colour_temperature_zero_means_hue_and_saturation() {
        assert_eq!(
            coloured(0, 100).command().unwrap(),
            Command::HueSaturation {
                brightness: 50,
                hue: 0,
                saturation: 100
            }
        );
    }

    #[test]
    fn a_colour_temperature_means_white() {
        assert_eq!(
            bulb("A", "Hall").command().unwrap(),
            Command::White {
                brightness: 50,
                kelvin: 2700
            }
        );
    }

    #[test]
    fn states_a_bulb_would_reject_are_errors() {
        let no_colour = BulbState {
            hue: None,
            saturation: None,
            color_temp: 0,
            ..bulb("A", "Hall")
        };
        let dim = BulbState {
            brightness: 0,
            ..bulb("A", "Hall")
        };
        let cold = BulbState {
            color_temp: 9000,
            ..bulb("A", "Hall")
        };
        for state in [
            no_colour,
            dim,
            cold,
            coloured(120, 0),
            coloured(120, 300),
            coloured(361, 50),
        ] {
            assert!(state.command().is_err(), "{state:?}");
        }
    }

    #[test]
    fn name_filters_match_part_of_a_name_ignoring_case() {
        assert!(name_matches("Living Room 1", &[]));
        assert!(name_matches("Living Room 1", &["living".into()]));
        assert!(name_matches("balcony 1", &["hall".into(), "BALC".into()]));
        assert!(!name_matches("Kitchen 1", &["living".into()]));
    }

    #[test]
    fn scene_name_becomes_a_lower_case_json_file() {
        let dir = Path::new("scenes");
        assert_eq!(
            path(dir, "Living-Relax_2").unwrap(),
            dir.join("living-relax_2.json")
        );
    }

    #[test]
    fn scene_names_cannot_leave_the_folder() {
        for name in ["", "..", r"..\x", "../x", "a.b", r"C:\x", "a b"] {
            assert!(path(Path::new("scenes"), name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn stored_scene_loads_unchanged() {
        let dir = TempDir::new("round-trip");
        let file = dir.0.join("new-folder").join("relax.json");
        let states = vec![coloured(240, 96), bulb("B", "Kitchen")];
        store(&file, &states).unwrap();
        assert_eq!(load(&file).unwrap(), Some(states));
    }

    #[test]
    fn scene_files_from_the_first_version_still_load() {
        let dir = TempDir::new("old-format");
        let file = dir.0.join("relax.json");
        fs::write(
            &file,
            r#"[{"device_id": "A", "name": "Hall", "on": true, "brightness": 7,
                 "hue": 56, "saturation": 100, "color_temp": 0}]"#,
        )
        .unwrap();
        let states = load(&file).unwrap().unwrap();
        assert!(states[0].command().is_ok());
    }

    #[test]
    fn missing_scene_is_not_an_error() {
        let dir = TempDir::new("missing");
        assert_eq!(load(&dir.0.join("nothing.json")).unwrap(), None);
        assert!(names(&dir.0.join("no-folder")).unwrap().is_empty());
    }

    #[test]
    fn unreadable_or_damaged_scene_names_the_file() {
        let dir = TempDir::new("damaged");
        for (name, bytes) in [("cut.json", &b"[{"[..]), ("binary.json", &[0xff, 0xfe][..])] {
            let file = dir.0.join(name);
            fs::write(&file, bytes).unwrap();
            let error = format!("{:#}", load(&file).unwrap_err());
            assert!(error.contains(name), "{error}");
        }
    }

    #[test]
    fn only_json_files_are_listed_as_scenes() {
        let dir = TempDir::new("names");
        for file in ["relax.json", "bright.json", "notes.txt", "relax.json.tmp"] {
            fs::write(dir.0.join(file), "[]").unwrap();
        }
        assert_eq!(names(&dir.0).unwrap(), ["bright", "relax"]);
    }
}
