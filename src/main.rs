//! Save the current state of Tapo colour bulbs as a named scene, and replay it.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use futures::future::join_all;
use serde::{Deserialize, Serialize};
use tapo::{ApiClient, ColorLightHandler, DiscoveryResult, StreamExt};

mod login;

const TIMEOUT_SECONDS: u64 = 10;

const USAGE: &str = "Usage:
  tapo-scenes find                      find devices (no login needed)
  tapo-scenes list                      show each bulb's current settings
  tapo-scenes save <scene> [name ...]   save current settings as a scene
  tapo-scenes run <scene>               apply a saved scene
  tapo-scenes scenes                    list saved scenes
  tapo-scenes logout                    forget the saved login

Names after <scene> limit it to bulbs whose name contains one of them,
for example: tapo-scenes save living-relax \"living\"";

#[derive(Serialize, Deserialize, Clone)]
struct BulbState {
    device_id: String,
    name: String,
    on: bool,
    brightness: u8,
    hue: Option<u16>,
    saturation: Option<u16>,
    color_temp: u16,
}

impl BulbState {
    fn describe(&self) -> String {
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

struct Bulb {
    handler: ColorLightHandler,
    state: BulbState,
    firmware: String,
}

fn target() -> String {
    std::env::var("TAPO_DISCOVERY_TARGET").unwrap_or_else(|_| "192.168.1.255".into())
}

/// Scenes live next to the program, so it works from any folder.
fn scene_dir() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().context("program has no folder")?.join("scenes"))
}

fn scene_path(name: &str) -> Result<PathBuf> {
    let valid = !name.is_empty()
        && name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("Scene names can use letters, numbers, - and _ only.");
    }
    Ok(scene_dir()?.join(format!("{}.json", name.to_lowercase())))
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

async fn bulbs() -> Result<Vec<Bulb>> {
    let (login, source) = login::get()?;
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

    // Only keep a login that has been shown to work.
    match source {
        login::Source::Typed if !bulbs.is_empty() => {
            login::save(&login)?;
            println!("Login saved in Windows Credential Manager. `tapo-scenes logout` removes it.");
        }
        login::Source::Saved if bulbs.is_empty() => {
            println!("If your password has changed, run `tapo-scenes logout` and try again.");
        }
        _ => {}
    }
    Ok(bulbs)
}

async fn list() -> Result<()> {
    for bulb in bulbs().await? {
        println!("  {:<18} {}  [firmware {}]", bulb.state.name, bulb.state.describe(), bulb.firmware);
    }
    Ok(())
}

async fn save(scene: &str, filters: &[String]) -> Result<()> {
    let path = scene_path(scene)?;
    let filters: Vec<String> = filters.iter().map(|f| f.to_lowercase()).collect();
    let states: Vec<BulbState> = bulbs()
        .await?
        .into_iter()
        .map(|b| b.state)
        .filter(|s| {
            let name = s.name.to_lowercase();
            filters.is_empty() || filters.iter().any(|f| name.contains(f))
        })
        .collect();

    if states.is_empty() {
        bail!("No matching bulbs, so nothing was saved.");
    }
    std::fs::create_dir_all(scene_dir()?)?;
    std::fs::write(&path, serde_json::to_string_pretty(&states)?)?;
    for s in &states {
        println!("  {:<18} {}", s.name, s.describe());
    }
    println!("Saved {} bulb(s) to '{scene}'. Check none are missing.", states.len());
    Ok(())
}

async fn apply(handler: &ColorLightHandler, state: &BulbState) -> Result<()> {
    if !state.on {
        handler.off().await?;
        return Ok(());
    }
    let change = handler.set().on().brightness(state.brightness);
    let change = match (state.color_temp, state.hue, state.saturation) {
        (0, Some(hue), Some(saturation)) => change.hue_saturation(hue, u8::try_from(saturation)?),
        (kelvin, _, _) => change.color_temperature(kelvin),
    };
    change.send(handler).await?;
    Ok(())
}

async fn run(scene: &str) -> Result<()> {
    let path = scene_path(scene)?;
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("No saved scene called '{scene}'."))?;
    let states: Vec<BulbState> = serde_json::from_str(&text)?;
    let bulbs = bulbs().await?;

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
    let Ok(entries) = std::fs::read_dir(scene_dir()?) else {
        println!("No scenes saved yet.");
        return Ok(());
    };
    for entry in entries {
        if let Some(name) = entry?.path().file_stem() {
            println!("  {}", name.to_string_lossy());
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["find"] => find().await,
        ["list"] => list().await,
        ["save", scene, ..] => save(scene, &args[2..]).await,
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
