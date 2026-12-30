//! The TP-Link login, kept in Windows Credential Manager for this Windows user.

use std::io::{self, Write};

use anyhow::{Context, Result};
use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "tapo-scenes";
const ACCOUNT: &str = "tp-link";

#[derive(Serialize, Deserialize)]
pub struct Login {
    pub email: String,
    pub password: String,
}

pub enum Source {
    Saved,
    Typed,
    Environment,
}

fn entry() -> Result<Entry> {
    Entry::new(SERVICE, ACCOUNT).context("could not open Windows Credential Manager")
}

/// Environment variables win, then the saved login, then a prompt.
pub fn get() -> Result<(Login, Source)> {
    if let (Ok(email), Ok(password)) = (
        std::env::var("TAPO_USERNAME"),
        std::env::var("TAPO_PASSWORD"),
    ) {
        return Ok((Login { email, password }, Source::Environment));
    }

    match entry()?.get_password() {
        Ok(text) => {
            let login = serde_json::from_str(&text)
                .context("the saved login is unreadable; run `tapo-scenes logout`")?;
            Ok((login, Source::Saved))
        }
        Err(keyring::Error::NoEntry) => Ok((prompt()?, Source::Typed)),
        Err(e) => Err(e).context("could not read the saved login"),
    }
}

fn prompt() -> Result<Login> {
    print!("TP-Link account email: ");
    io::stdout().flush()?;
    let mut email = String::new();
    io::stdin().read_line(&mut email)?;
    let password = rpassword::prompt_password("TP-Link password (hidden): ")?;
    Ok(Login {
        email: email.trim().to_string(),
        password,
    })
}

pub fn save(login: &Login) -> Result<()> {
    entry()?
        .set_password(&serde_json::to_string(login)?)
        .context("could not save the login")
}

/// Returns false if there was no saved login.
pub fn forget() -> Result<bool> {
    match entry()?.delete_credential() {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(e).context("could not remove the saved login"),
    }
}
