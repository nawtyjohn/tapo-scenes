//! Save the current state of Tapo colour bulbs as a named scene, and replay it.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use futures::future::join_all;
use tapo::{ApiClient, ColorLightHandler, DiscoveryResult, StreamExt};

mod login;
mod scene;

use login::{FollowUp, PASSWORD_VARIABLE, Source, USERNAME_VARIABLE};
use scene::{BulbState, Command};

const TIMEOUT_SECONDS: u64 = 10;

const USAGE: &str = "Usage:
  tapo-scenes find                      find devices (no login needed)
  tapo-scenes list                      show each bulb's current settings
  tapo-scenes save <scene> [name ...] [--force]
                                        save current settings as a scene
  tapo-scenes run <scene>               apply a saved scene
  tapo-scenes scenes                    list saved scenes
  tapo-scenes logout                    forget the saved login

Names after <scene> limit it to bulbs whose name contains one of them,
for example: tapo-scenes save living-relax \"living\"

save writes nothing if a device could not be read, a name matches no bulb, or
an existing scene would lose a bulb. --force saves anyway.";

struct Bulb {
    handler: ColorLightHandler,
    state: BulbState,
    firmware: String,
    light_effect: bool,
}

fn target() -> String {
    std::env::var("TAPO_DISCOVERY_TARGET").unwrap_or_else(|_| "192.168.1.255".into())
}

/// Scenes live next to the program, so it works from any folder.
fn scene_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().context("program has no folder")?.join("scenes"))
}

async fn find() -> Result<()> {
    println!("Searching for {TIMEOUT_SECONDS} seconds...");
    let mut stream = ApiClient::discover_devices_raw(target(), TIMEOUT_SECONDS).await?;
    let mut count = 0;
    while let Some(item) = stream.next().await {
        match item {
            Ok(found) => {
                let text = |key: &str| {
                    found.message["result"][key].as_str().unwrap_or("?").to_string()
                };
                let login = found.message["result"]["mgt_encrypt_schm"]["encrypt_type"]
                    .as_str()
                    .unwrap_or("?");
                println!("  {:<16} {:<18} login type {login}", found.ip.to_string(), text("device_model"));
                count += 1;
            }
            Err(e) => eprintln!("  search error: {e}"),
        }
    }
    println!("{count} device(s) answered.");
    Ok(())
}

/// What a search found: the colour bulbs, and how many devices could not be read.
struct Scan {
    bulbs: Vec<Bulb>,
    failures: usize,
}

async fn scan() -> Result<Scan> {
    let (login, source) = login::get()?;
    if source == Source::Environment {
        println!("Using the login from {USERNAME_VARIABLE} and {PASSWORD_VARIABLE}.");
    }
    println!("Searching for bulbs...");
    let mut stream = ApiClient::new(login.email.clone(), login.password.clone())
        .discover_devices(target(), TIMEOUT_SECONDS)
        .await?;

    let mut bulbs = Vec::new();
    let mut failures = 0;
    while let Some(item) = stream.next().await {
        match item {
            Ok(DiscoveryResult::ColorLight { handler, .. }) => {
                match handler.get_device_info().await {
                    Ok(info) => bulbs.push(Bulb {
                        state: BulbState {
                            device_id: info.device_id,
                            name: info.nickname,
                            on: info.device_on,
                            brightness: info.brightness,
                            hue: info.hue,
                            saturation: info.saturation,
                            color_temp: info.color_temp,
                        },
                        firmware: info.fw_ver,
                        light_effect: info.dynamic_light_effect_enable == Some(true),
                        handler,
                    }),
                    Err(e) => {
                        eprintln!("  could not read a bulb: {e}");
                        failures += 1;
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("  could not connect to a device: {e}");
                failures += 1;
            }
        }
    }

    bulbs.sort_by(|a, b| a.state.name.cmp(&b.state.name));
    println!("Read {} colour bulb(s); {failures} failure(s).", bulbs.len());

    match login::follow_up(source, bulbs.len()) {
        // Storing the login is a convenience, so failing to must not stop the command.
        FollowUp::Save => match login::save(&login) {
            Ok(()) => println!(
                "Login saved in Windows Credential Manager. `tapo-scenes logout` removes it."
            ),
            Err(e) => eprintln!("  warning: {e:#}"),
        },
        FollowUp::ExplainNotSaved => println!(
            "The login was not saved, because no colour bulb was read with it. \
             You will be asked again next time."
        ),
        FollowUp::CheckSaved => {
            println!("If your password has changed, run `tapo-scenes logout` and try again.");
        }
        FollowUp::CheckEnvironment => println!(
            "Check {USERNAME_VARIABLE} and {PASSWORD_VARIABLE}, which are used instead of \
             any saved login."
        ),
        FollowUp::Nothing => {}
    }
    Ok(Scan { bulbs, failures })
}

async fn list() -> Result<()> {
    for bulb in scan().await?.bulbs {
        println!("  {:<18} {}  [firmware {}]", bulb.state.name, bulb.state.describe(), bulb.firmware);
    }
    Ok(())
}

async fn save(scene: &str, filters: &[String], force: bool) -> Result<()> {
    let path = scene::path(&scene_dir()?, scene)?;
    // Read the old scene first, so a damaged one is reported before the search.
    let old = if force {
        Vec::new()
    } else {
        scene::load(&path)
            .context("cannot check the existing scene; --force replaces it")?
            .unwrap_or_default()
    };
    let Scan { bulbs, failures } = scan().await?;
    let names: Vec<&str> = bulbs.iter().map(|b| b.state.name.as_str()).collect();
    let unmatched = scene::unmatched_filters(filters, &names);
    let selected: Vec<Bulb> = bulbs
        .into_iter()
        .filter(|b| scene::name_matches(&b.state.name, filters))
        .collect();

    if selected.is_empty() {
        bail!("No matching bulbs, so nothing was saved.");
    }
    check_replayable(&selected)?;
    let states: Vec<BulbState> = selected.into_iter().map(|b| b.state).collect();
    let objections = scene::save_objections(&old, &states, failures, &unmatched);
    for objection in &objections {
        eprintln!("  {objection}");
    }
    if !objections.is_empty() && !force {
        bail!("Nothing was saved. Fix the above, or add --force to save anyway.");
    }
    scene::store(&path, &states)?;
    for s in &states {
        println!("  {:<18} {}", s.name, s.describe());
    }
    println!("Saved {} bulb(s) to '{scene}'. Check none are missing.", states.len());
    Ok(())
}

/// Refuses states `run` could not apply, and warns about what a scene cannot hold.
fn check_replayable(bulbs: &[Bulb]) -> Result<()> {
    let mut rejected = 0;
    for bulb in bulbs {
        let name = &bulb.state.name;
        if bulb.light_effect {
            eprintln!("  warning: {name} is running a light effect, which a scene does not store.");
        }
        if let Err(e) = bulb.state.command() {
            eprintln!("  {name}: cannot be replayed: {e}");
            rejected += 1;
        }
    }
    if rejected > 0 {
        bail!("Nothing was saved. Change those bulbs in the Tapo app and save again.");
    }
    Ok(())
}

async fn apply(handler: &ColorLightHandler, state: &BulbState) -> Result<()> {
    match state.command()? {
        Command::Off => handler.off().await?,
        Command::HueSaturation {
            brightness,
            hue,
            saturation,
        } => {
            let change = handler.set().on().brightness(brightness);
            change.hue_saturation(hue, saturation).send(handler).await?;
        }
        Command::White { brightness, kelvin } => {
            let change = handler.set().on().brightness(brightness);
            change.color_temperature(kelvin).send(handler).await?;
        }
    }
    Ok(())
}

async fn run(scene: &str) -> Result<()> {
    let path = scene::path(&scene_dir()?, scene)?;
    let states =
        scene::load(&path)?.with_context(|| format!("No saved scene called '{scene}'."))?;
    let bulbs = scan().await?.bulbs;

    let results = join_all(states.iter().map(|state| {
        let bulb = bulbs.iter().find(|b| b.state.device_id == state.device_id);
        async move {
            match bulb {
                Some(bulb) => apply(&bulb.handler, state).await,
                None => Err(anyhow::anyhow!("not found on the network")),
            }
        }
    }))
    .await;

    let mut failed = 0;
    for (state, result) in states.iter().zip(results) {
        if let Err(e) = result {
            eprintln!("  {}: {e}", state.name);
            failed += 1;
        }
    }
    println!("Applied '{scene}' to {} of {} bulb(s).", states.len() - failed, states.len());
    if failed > 0 {
        bail!("Some bulbs were not set.");
    }
    Ok(())
}

fn scenes() -> Result<()> {
    let names = scene::names(&scene_dir()?)?;
    if names.is_empty() {
        println!("No scenes saved yet.");
    }
    for name in names {
        println!("  {name}");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["find"] => find().await,
        ["list"] => list().await,
        ["save", rest @ ..] if rest.iter().any(|a| *a != "--force") => {
            let force = rest.contains(&"--force");
            let mut words = rest.iter().filter(|a| **a != "--force");
            let scene = words.next().context("save needs a scene name")?;
            let filters: Vec<String> = words.map(ToString::to_string).collect();
            save(scene, &filters, force).await
        }
        ["run", scene] => run(scene).await,
        ["scenes"] => scenes(),
        ["logout"] => {
            if login::forget()? {
                println!("Saved login removed.");
            } else {
                println!("No saved login.");
            }
            Ok(())
        }
        _ => {
            println!("{USAGE}");
            Ok(())
        }
    }
}
