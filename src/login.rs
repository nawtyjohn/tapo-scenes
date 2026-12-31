//! The TP-Link login, kept in Windows Credential Manager for this Windows user.

use std::env::VarError;
use std::io::{self, Write};

use anyhow::{Context, Result, bail};
use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "tapo-scenes";
const ACCOUNT: &str = "tp-link";

pub const USERNAME_VARIABLE: &str = "TAPO_USERNAME";
pub const PASSWORD_VARIABLE: &str = "TAPO_PASSWORD";

#[derive(Serialize, Deserialize)]
pub struct Login {
    pub email: String,
    pub password: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Saved,
    Typed,
    Environment,
}

/// What to do about the login once the search has finished.
#[derive(Debug, PartialEq, Eq)]
pub enum FollowUp {
    Nothing,
    /// A typed login has been shown to work, so keep it.
    Save,
    ExplainNotSaved,
    CheckSaved,
    CheckEnvironment,
}

pub fn follow_up(source: Source, bulbs_read: usize) -> FollowUp {
    match (source, bulbs_read) {
        (Source::Typed, 0) => FollowUp::ExplainNotSaved,
        (Source::Typed, _) => FollowUp::Save,
        (Source::Saved, 0) => FollowUp::CheckSaved,
        (Source::Environment, 0) => FollowUp::CheckEnvironment,
        (Source::Saved | Source::Environment, _) => FollowUp::Nothing,
    }
}

fn entry() -> Result<Entry> {
    Entry::new(SERVICE, ACCOUNT).context("could not open Windows Credential Manager")
}

/// Environment variables win, then the saved login, then a prompt.
pub fn get() -> Result<(Login, Source)> {
    let environment = from_environment(
        variable(USERNAME_VARIABLE)?,
        variable(PASSWORD_VARIABLE)?,
    )?;
    if let Some(login) = environment {
        return Ok((login, Source::Environment));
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

fn variable(name: &str) -> Result<Option<String>> {
    read_variable(name, std::env::var(name))
}

/// The error for a value that is not Unicode must not carry it: it may be a password.
fn read_variable(name: &str, read: Result<String, VarError>) -> Result<Option<String>> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => bail!("{name} is not valid Unicode."),
    }
}

/// The login given by the environment, if any. An empty variable counts as unset.
fn from_environment(email: Option<String>, password: Option<String>) -> Result<Option<Login>> {
    let set = |value: Option<String>| value.filter(|v| !v.is_empty());
    match (set(email), set(password)) {
        (Some(email), Some(password)) => Ok(Some(Login { email, password })),
        (None, None) => Ok(None),
        _ => bail!("Set both {USERNAME_VARIABLE} and {PASSWORD_VARIABLE}, or neither."),
    }
}

/// Checks a line read from the email prompt; `read` is zero at end of input.
fn entered_email(read: usize, line: &str) -> Result<String> {
    let email = line.trim();
    if read == 0 || email.is_empty() {
        bail!("No email entered, so no login was tried.");
    }
    Ok(email.to_string())
}

fn entered_password(password: String) -> Result<String> {
    if password.is_empty() {
        bail!("No password entered, so no login was tried.");
    }
    Ok(password)
}

fn prompt() -> Result<Login> {
    print!("TP-Link account email: ");
    io::stdout().flush()?;
    let mut line = String::new();
    let read = io::stdin().read_line(&mut line)?;
    let email = entered_email(read, &line)?;
    let password = entered_password(rpassword::prompt_password("TP-Link password (hidden): ")?)?;
    Ok(Login { email, password })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(email: &str, password: &str) -> Result<Option<Login>> {
        let value = |v: &str| (v != "-").then(|| v.to_string());
        from_environment(value(email), value(password))
    }

    #[test]
    fn environment_login_needs_both_variables() {
        let login = environment("a@example.com", "secret").unwrap().unwrap();
        assert_eq!(login.email, "a@example.com");
        assert_eq!(login.password, "secret");
        assert!(environment("-", "-").unwrap().is_none());
        assert!(environment("", "").unwrap().is_none());
        for (email, password) in [("a@example.com", "-"), ("-", "secret"), ("", "secret")] {
            assert!(environment(email, password).is_err());
        }
    }

    #[test]
    fn a_value_that_is_not_unicode_is_never_shown() {
        for name in [USERNAME_VARIABLE, PASSWORD_VARIABLE] {
            // The error carries whatever it is given, so plain text shows any leak.
            let read = Err(VarError::NotUnicode("hunter2".into()));
            let error = read_variable(name, read).err().unwrap();
            let shown = format!("{error} {error:#} {error:?}");
            assert!(shown.contains(name), "{shown}");
            assert!(!shown.contains("hunter2"), "{shown}");
        }
    }

    #[test]
    fn typed_email_is_trimmed_and_required() {
        assert_eq!(
            entered_email(16, "a@example.com\r\n").unwrap(),
            "a@example.com"
        );
        assert!(entered_email(0, "").is_err());
        assert!(entered_email(2, "\r\n").is_err());
    }

    #[test]
    fn typed_password_is_required_and_kept_as_typed() {
        assert_eq!(entered_password(" a b ".into()).unwrap(), " a b ");
        assert!(entered_password(String::new()).is_err());
    }

    #[test]
    fn only_a_login_that_worked_is_saved() {
        assert_eq!(follow_up(Source::Typed, 1), FollowUp::Save);
        assert_eq!(follow_up(Source::Typed, 0), FollowUp::ExplainNotSaved);
        assert_eq!(follow_up(Source::Saved, 1), FollowUp::Nothing);
        assert_eq!(follow_up(Source::Environment, 1), FollowUp::Nothing);
    }

    #[test]
    fn the_hint_fits_where_the_login_came_from() {
        assert_eq!(follow_up(Source::Saved, 0), FollowUp::CheckSaved);
        assert_eq!(follow_up(Source::Environment, 0), FollowUp::CheckEnvironment);
    }
}
