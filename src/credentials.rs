//! Native operating-system credential-store adapter for CLI sessions.

use anyhow::{anyhow, Context as _, Result};
use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE_NAME: &str = "serveros-cli";

/// Tokens are kept in the native OS credential store, never in config.toml.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: String,
}

fn entry(context_name: &str, panel_url: &str) -> Result<Entry> {
    let account = format!("{context_name}@{panel_url}");
    Entry::new(SERVICE_NAME, &account)
        .map_err(|error| anyhow!("Could not open the operating system credential store: {error}"))
}

pub fn load(context_name: &str, panel_url: &str) -> Result<Option<Tokens>> {
    let credential = entry(context_name, panel_url)?;
    match credential.get_password() {
        Ok(secret) => {
            let tokens = serde_json::from_str(&secret)
                .context("The saved Server OS credential is invalid. Sign in again with serveros auth login.")?;
            Ok(Some(tokens))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(anyhow!(
            "Could not read the operating system credential store ({error}). Unlock your desktop keyring and retry. Credentials are not written to disk."
        )),
    }
}

pub fn store(context_name: &str, panel_url: &str, tokens: &Tokens) -> Result<()> {
    let credential = entry(context_name, panel_url)?;
    let secret = serde_json::to_string(tokens)?;
    credential.set_password(&secret).map_err(|error| anyhow!(
        "Could not save credentials in the operating system keyring ({error}). Unlock your desktop keyring and retry."
    ))
}

pub fn delete(context_name: &str, panel_url: &str) -> Result<()> {
    let credential = entry(context_name, panel_url)?;
    match credential.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(anyhow!(
            "Could not remove credentials from the operating system keyring: {error}"
        )),
    }
}
