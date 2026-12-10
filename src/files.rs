use crate::{api::ApiClient, encode_segment, value_string};
use anyhow::{bail, Result};
use comfy_table::Table;
use serde_json::{json, Value};
use std::path::Path;

pub fn validate_remote_path(path: &str) -> Result<()> {
    if path.is_empty()
        || path.len() > 4096
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || path.contains('\0')
        || path.chars().any(char::is_control)
        || path
            .replace('\\', "/")
            .split('/')
            .any(|part| part == ".." || part.starts_with(".server-os-archive-"))
    {
        bail!("Remote paths must be relative to the Server OS file root and cannot contain '..' or control characters.");
    }
    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.len() > 255
        || trimmed.starts_with(".server-os-archive-")
        || trimmed
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        bail!("Invalid remote file or folder name.");
    }
    Ok(())
}

pub async fn list(client: &mut ApiClient, server_id: &str, path: &str) -> Result<Value> {
    validate_remote_path(path)?;
    let response = client
        .get(&format!(
            "/servers/{}/host/files?path={}",
            encode_segment(server_id),
            encode_query(path)
        ))
        .await?;
    if response.get("items").and_then(Value::as_array).is_none() {
        bail!("The Server OS API returned an invalid remote file listing.");
    }
    Ok(response)
}

pub async fn upload(
    client: &mut ApiClient,
    server_id: &str,
    local_path: &Path,
    destination: &str,
) -> Result<Value> {
    validate_remote_path(destination)?;
    client
        .upload_file(
            &format!("/servers/{}/host/files", encode_segment(server_id)),
            local_path,
            destination,
        )
        .await
}

pub async fn download(
    client: &mut ApiClient,
    server_id: &str,
    remote_path: &str,
    local_path: &Path,
    overwrite: bool,
) -> Result<u64> {
    validate_remote_path(remote_path)?;
    client
        .download_file(
            &format!(
                "/servers/{}/host/files?download={}",
                encode_segment(server_id),
                encode_query(remote_path)
            ),
            local_path,
            overwrite,
        )
        .await
}

pub async fn create_file(
    client: &mut ApiClient,
    server_id: &str,
    directory: &str,
    name: &str,
) -> Result<Value> {
    validate_remote_path(directory)?;
    validate_name(name)?;
    client
        .post(
            &format!("/servers/{}/host/files/file", encode_segment(server_id)),
            json!({ "path": directory, "name": name }),
        )
        .await
}

pub async fn create_folder(
    client: &mut ApiClient,
    server_id: &str,
    directory: &str,
    name: &str,
) -> Result<Value> {
    validate_remote_path(directory)?;
    validate_name(name)?;
    client
        .post(
            &format!("/servers/{}/host/files/folder", encode_segment(server_id)),
            json!({ "path": directory, "name": name }),
        )
        .await
}

pub async fn rename(
    client: &mut ApiClient,
    server_id: &str,
    path: &str,
    new_name: &str,
) -> Result<Value> {
    validate_remote_path(path)?;
    validate_name(new_name)?;
    client
        .patch(
            &format!("/servers/{}/host/files", encode_segment(server_id)),
            json!({ "path": path, "newName": new_name }),
        )
        .await
}

pub async fn delete(client: &mut ApiClient, server_id: &str, paths: &[String]) -> Result<Value> {
    validate_paths(paths)?;
    client
        .delete_with_body(
            &format!("/servers/{}/host/files", encode_segment(server_id)),
            json!({ "paths": paths }),
        )
        .await
}

pub async fn transfer(
    client: &mut ApiClient,
    server_id: &str,
    paths: &[String],
    destination: &str,
    mode: &str,
) -> Result<Value> {
    validate_paths(paths)?;
    validate_remote_path(destination)?;
    if !matches!(mode, "copy" | "move") {
        bail!("File transfer mode must be copy or move.");
    }
    client
        .post(
            &format!("/servers/{}/host/files/transfer", encode_segment(server_id)),
            json!({ "paths": paths, "destination": destination, "mode": mode }),
        )
        .await
}

pub async fn duplicate(client: &mut ApiClient, server_id: &str, paths: &[String]) -> Result<Value> {
    validate_paths(paths)?;
    client
        .post(
            &format!(
                "/servers/{}/host/files/duplicate",
                encode_segment(server_id)
            ),
            json!({ "paths": paths }),
        )
        .await
}

pub async fn restore(client: &mut ApiClient, server_id: &str, paths: &[String]) -> Result<Value> {
    validate_paths(paths)?;
    client
        .post(
            &format!("/servers/{}/host/files/restore", encode_segment(server_id)),
            json!({ "paths": paths }),
        )
        .await
}

fn validate_paths(paths: &[String]) -> Result<()> {
    if paths.is_empty() || paths.len() > 30 {
        bail!("Select between 1 and 30 remote paths.");
    }
    for path in paths {
        validate_remote_path(path)?;
    }
    Ok(())
}

fn encode_query(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub fn print_listing(listing: &Value) {
    let items = listing
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    println!(
        "{}  ({})",
        value_string(listing, "path"),
        value_string(listing, "root")
    );
    if items.is_empty() {
        println!("Directory is empty.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec!["TYPE", "NAME", "SIZE", "READ", "WRITE", "MODIFIED"]);
    for item in items {
        let kind = value_string(&item, "type");
        let size = item
            .get("size")
            .and_then(Value::as_u64)
            .map(format_bytes)
            .unwrap_or_else(|| {
                if kind == "folder" {
                    "—".into()
                } else {
                    "unknown".into()
                }
            });
        let modified = item
            .get("modifiedAt")
            .map(Value::to_string)
            .unwrap_or_else(|| "—".into());
        table.add_row(vec![
            if kind == "folder" { "DIR" } else { "FILE" }.to_owned(),
            value_string(&item, "name"),
            size,
            value_string(&item, "readable"),
            value_string(&item, "writable"),
            modified,
        ]);
    }
    println!("{table}");
}

fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_paths_are_relative_and_reject_traversal() {
        assert!(validate_remote_path(".").is_ok());
        assert!(validate_remote_path("var/log").is_ok());
        assert!(validate_remote_path("var/../etc").is_err());
        assert!(validate_remote_path("/etc/passwd").is_err());
        assert!(validate_remote_path("C:\\Windows").is_err());
        assert!(validate_remote_path(".server-os-archive-stage").is_err());
        assert!(validate_remote_path("var/\nlog").is_err());
    }

    #[test]
    fn names_reject_path_separators_and_reserved_archive_prefix() {
        assert!(validate_name("release.tar.gz").is_ok());
        assert!(validate_name("../etc").is_err());
        assert!(validate_name("nested/name").is_err());
        assert!(validate_name(".server-os-archive-stage").is_err());
    }

    #[test]
    fn query_encoding_keeps_paths_inside_one_parameter() {
        assert_eq!(
            encode_query("var/log/nginx access.log"),
            "var%2Flog%2Fnginx%20access%2Elog"
        );
    }
}
