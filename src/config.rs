use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    net::IpAddr,
    path::PathBuf,
};
use url::Url;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub contexts: BTreeMap<String, ServerContext>,
    pub current_context: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerContext {
    pub url: String,
    pub default_server_id: Option<String>,
}

pub fn config_path() -> Result<PathBuf> {
    let root =
        dirs::config_dir().context("Could not determine the operating system config directory")?;
    Ok(root.join("serveros").join("config.toml"))
}

pub fn load() -> Result<Config> {
    let path = config_path()?;
    if !path.exists() {
        return Ok(Config::default());
    }
    let source =
        fs::read_to_string(&path).with_context(|| format!("Could not read {}", path.display()))?;
    toml::from_str(&source).with_context(|| format!("Invalid configuration in {}", path.display()))
}

pub fn save(config: &Config) -> Result<()> {
    let path = config_path()?;
    let directory = path
        .parent()
        .context("Config path has no parent directory")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("Could not create {}", directory.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }

    let temporary = path.with_file_name(format!("config.toml.{}.tmp", std::process::id()));
    let serialized = toml::to_string_pretty(config)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options
        .open(&temporary)
        .with_context(|| format!("Could not create {}", temporary.display()))?;
    file.write_all(serialized.as_bytes())?;
    file.sync_all()?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
    }

    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(&path)?;
    }

    fs::rename(&temporary, &path)
        .with_context(|| format!("Could not update {}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }

    Ok(())
}

pub fn validate_context_name(name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        });
    if !valid {
        bail!("Context names must be 1–64 characters and contain only letters, numbers, dots, hyphens or underscores.");
    }
    Ok(())
}

/// Accept a panel origin, optionally including its canonical /api/v1 suffix.
/// Credentials and arbitrary URL paths are rejected so tokens cannot be sent
/// to a surprising endpoint.
pub fn normalize_base_url(input: &str) -> Result<String> {
    let mut url =
        Url::parse(input.trim()).context("Enter a valid panel URL, including https://")?;

    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("Panel URLs cannot contain credentials, query parameters or fragments.");
    }

    let host = url.host_str().unwrap_or_default();
    let normalized_host = host.trim_start_matches('[').trim_end_matches(']');
    let loopback = normalized_host.eq_ignore_ascii_case("localhost")
        || normalized_host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    if url.scheme() != "https" && !(url.scheme() == "http" && loopback) {
        bail!("HTTPS is required for remote panels. Plain HTTP is allowed only for localhost or a loopback address.");
    }

    let path = url.path().trim_end_matches('/');
    if !path.is_empty() && path != "/api/v1" {
        bail!("Use the panel origin, optionally ending in /api/v1. Custom URL paths are not supported.");
    }

    url.set_path("");
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_panel_origin_and_api_prefix() {
        assert_eq!(
            normalize_base_url("https://panel.example.com/").unwrap(),
            "https://panel.example.com"
        );
        assert_eq!(
            normalize_base_url("https://panel.example.com/api/v1").unwrap(),
            "https://panel.example.com"
        );
    }

    #[test]
    fn permits_http_only_for_loopback() {
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8080").unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(normalize_base_url("http://panel.example.com").is_err());
    }

    #[test]
    fn rejects_credentials_queries_and_unexpected_paths() {
        assert!(normalize_base_url("https://user:pass@panel.example.com").is_err());
        assert!(normalize_base_url("https://panel.example.com/?token=secret").is_err());
        assert!(normalize_base_url("https://panel.example.com/admin").is_err());
    }

    #[test]
    fn validates_context_names() {
        assert!(validate_context_name("production-eu").is_ok());
        assert!(validate_context_name("../production").is_err());
        assert!(validate_context_name("").is_err());
    }
}
