//! The command line: what the arguments ask for.

pub const USAGE: &str = "Usage:
  tapo-scenes find                      find devices (no login needed)
  tapo-scenes list                      show each bulb's current settings
  tapo-scenes save <scene> [name ...] [--force]
                                        save current settings as a scene
  tapo-scenes run <scene>               apply a saved scene
  tapo-scenes scenes                    list saved scenes
  tapo-scenes logout                    forget the saved login
  tapo-scenes help                      show this text

Names after <scene> limit it to bulbs whose name contains one of them,
for example: tapo-scenes save living-relax \"living\"

save writes nothing if a device could not be read, a name matches no bulb, or
an existing scene would lose a bulb. --force saves anyway, still listing these.

No other argument may start with -.";

const FORCE: &str = "--force";

#[derive(Debug, PartialEq, Eq)]
pub enum Invocation {
    Help,
    Find,
    List,
    Save {
        scene: String,
        filters: Vec<String>,
        force: bool,
    },
    Run(String),
    Scenes,
    Logout,
}

/// Returns `None` for an unknown command or the wrong arguments, which include
/// any unexpected argument that looks like an option.
pub fn parse(args: &[&str]) -> Option<Invocation> {
    Some(match args {
        [] | ["help" | "--help" | "-h"] => Invocation::Help,
        ["find"] => Invocation::Find,
        ["list"] => Invocation::List,
        ["save", rest @ ..] => {
            let words: Vec<&str> = rest.iter().copied().filter(|a| *a != FORCE).collect();
            if words.iter().any(|word| is_option(word)) {
                return None;
            }
            let [scene, names @ ..] = words.as_slice() else {
                return None;
            };
            Invocation::Save {
                scene: (*scene).to_string(),
                filters: names.iter().map(ToString::to_string).collect(),
                force: rest.contains(&FORCE),
            }
        }
        ["run", scene] if !is_option(scene) => Invocation::Run((*scene).to_string()),
        ["scenes"] => Invocation::Scenes,
        ["logout"] => Invocation::Logout,
        _ => return None,
    })
}

fn is_option(argument: &str) -> bool {
    argument.starts_with('-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn save(filters: &[&str], force: bool) -> Option<Invocation> {
        Some(Invocation::Save {
            scene: "relax".into(),
            filters: filters.iter().map(ToString::to_string).collect(),
            force,
        })
    }

    #[test]
    fn help_is_asked_for_by_name_or_by_giving_nothing() {
        for args in [&[][..], &["help"], &["--help"], &["-h"]] {
            assert_eq!(parse(args), Some(Invocation::Help), "{args:?}");
        }
    }

    #[test]
    fn save_takes_names_and_force_in_any_position() {
        assert_eq!(parse(&["save", "relax"]), save(&[], false));
        assert_eq!(
            parse(&["save", "relax", "living", "hall"]),
            save(&["living", "hall"], false)
        );
        assert_eq!(
            parse(&["save", "relax", "living", "--force"]),
            save(&["living"], true)
        );
        assert_eq!(parse(&["save", "--force", "relax"]), save(&[], true));
    }

    #[test]
    fn run_takes_one_scene() {
        assert_eq!(
            parse(&["run", "relax"]),
            Some(Invocation::Run("relax".into()))
        );
    }

    #[test]
    fn other_option_like_arguments_are_rejected() {
        for args in [
            &["save", "--help"][..],
            &["save", "-h"],
            &["save", "relax", "--forse"],
            &["save", "relax", "-f"],
            &["save", "--force", "relax", "--Force"],
            &["save", "relax", "-"],
            &["run", "--help"],
            &["run", "--force"],
            &["list", "--force"],
            &["--force"],
            &["--version"],
        ] {
            assert_eq!(parse(args), None, "{args:?}");
        }
    }

    #[test]
    fn a_hyphen_inside_a_name_is_allowed() {
        assert_eq!(
            parse(&["run", "living-relax"]),
            Some(Invocation::Run("living-relax".into()))
        );
    }

    #[test]
    fn unknown_commands_and_wrong_arguments_are_rejected() {
        for args in [
            &["dance"][..],
            &["run"],
            &["run", "a", "b"],
            &["save"],
            &["save", "--force"],
            &["list", "extra"],
        ] {
            assert_eq!(parse(args), None, "{args:?}");
        }
    }
}
