//! Scenes: what a bulb was doing, how to replay it, and how it is kept on disk.
//!
//! Nothing here talks to a bulb or to Windows Credential Manager.

use std::fs;
use std::io::{ErrorKind, Write};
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

/// The filters that match none of the bulb `names`.
pub fn unmatched_filters<'a>(filters: &'a [String], names: &[&str]) -> Vec<&'a str> {
    filters
        .iter()
        .filter(|f| {
            !names
                .iter()
                .any(|name| name_matches(name, std::slice::from_ref(f)))
        })
        .map(String::as_str)
        .collect()
}

/// Why `new` should not be saved over `old` (empty if there is no scene yet).
/// Saving is safe only if this returns nothing.
pub fn save_objections(
    old: &[BulbState],
    new: &[BulbState],
    failures: usize,
    unmatched: &[&str],
) -> Vec<String> {
    let mut objections = Vec::new();
    if failures > 0 {
        objections.push(format!("{failures} device(s) could not be read"));
    }
    for filter in unmatched {
        objections.push(format!("no bulb name contains '{filter}'"));
    }
    let lost: Vec<&str> = old
        .iter()
        .filter(|o| !new.iter().any(|n| n.device_id == o.device_id))
        .map(|o| o.name.as_str())
        .collect();
    if !lost.is_empty() {
        objections.push(format!("the saved scene would lose: {}", lost.join(", ")));
    }
    objections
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

/// The scene a save to `path` would replace (empty if there is none). With
/// `force`, a scene that cannot be read or parsed also counts as none.
pub fn previous(path: &Path, force: bool) -> Result<Vec<BulbState>> {
    match load(path) {
        Ok(states) => Ok(states.unwrap_or_default()),
        Err(_) if force => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Writes a temporary file and renames it over `path`, so that an interrupted
/// save leaves any earlier scene as it was.
pub fn store(path: &Path, states: &[BulbState]) -> Result<()> {
    let text = serde_json::to_string_pretty(states)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    }
    let temporary = path.with_extension(format!("{EXTENSION}.tmp"));
    let written = write_synced(&temporary, text.as_bytes())
        .with_context(|| format!("could not write {}", temporary.display()))
        .and_then(|()| {
            fs::rename(&temporary, path)
                .with_context(|| format!("could not replace {}", path.display()))
        });
    if written.is_err() {
        // Best effort: the error being returned matters more than this one.
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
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
    fn reports_filters_that_match_no_bulb() {
        let filters = ["living".to_string(), "Hall".to_string()];
        assert_eq!(unmatched_filters(&filters, &["hall 1"]), ["living"]);
    }

    #[test]
    fn a_scene_with_every_old_bulb_may_be_saved() {
        let old = [bulb("A", "Hall")];
        let new = [bulb("A", "Hall renamed"), bulb("B", "Kitchen")];
        assert!(save_objections(&old, &new, 0, &[]).is_empty());
        assert!(save_objections(&[], &new, 0, &[]).is_empty());
    }

    #[test]
    fn losing_a_bulb_a_failed_read_or_an_unused_filter_blocks_a_save() {
        let old = [bulb("A", "Hall"), bulb("B", "Kitchen")];
        let new = [bulb("A", "Hall")];
        assert_eq!(
            save_objections(&old, &new, 2, &["sofa"]),
            [
                "2 device(s) could not be read",
                "no bulb name contains 'sofa'",
                "the saved scene would lose: Kitchen",
            ]
        );
    }

    #[test]
    fn storing_replaces_a_scene_and_leaves_no_temporary_file() {
        let dir = TempDir::new("replace");
        let file = dir.0.join("relax.json");
        store(&file, &[bulb("A", "Hall"), bulb("B", "Kitchen")]).unwrap();
        store(&file, &[bulb("A", "Hall")]).unwrap();
        assert_eq!(load(&file).unwrap(), Some(vec![bulb("A", "Hall")]));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn a_failed_store_keeps_the_old_scene() {
        let dir = TempDir::new("failed-store");
        let file = dir.0.join("relax.json");
        store(&file, &[bulb("A", "Hall")]).unwrap();
        // A folder where the temporary file goes makes the write fail.
        fs::create_dir(dir.0.join("relax.json.tmp")).unwrap();
        assert!(store(&file, &[bulb("B", "Kitchen")]).is_err());
        assert_eq!(load(&file).unwrap(), Some(vec![bulb("A", "Hall")]));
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
    fn a_forced_save_still_reads_the_scene_it_replaces() {
        let dir = TempDir::new("forced");
        let file = dir.0.join("relax.json");
        store(&file, &[bulb("A", "Hall"), bulb("B", "Kitchen")]).unwrap();
        for force in [false, true] {
            let old = previous(&file, force).unwrap();
            assert_eq!(
                save_objections(&old, &[bulb("A", "Hall")], 0, &[]),
                ["the saved scene would lose: Kitchen"]
            );
        }
    }

    #[test]
    fn only_a_forced_save_ignores_a_damaged_scene() {
        let dir = TempDir::new("forced-damaged");
        let file = dir.0.join("relax.json");
        assert!(previous(&file, false).unwrap().is_empty());
        fs::write(&file, "[{").unwrap();
        assert!(previous(&file, false).is_err());
        assert!(previous(&file, true).unwrap().is_empty());
        // A folder in place of the file cannot be read at all.
        let folder = dir.0.join("folder.json");
        fs::create_dir(&folder).unwrap();
        assert!(previous(&folder, false).is_err());
        assert!(previous(&folder, true).unwrap().is_empty());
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
