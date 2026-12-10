use crate::{api::ApiClient, encode_segment};
use anyhow::{bail, Result};
use serde_json::Value;

pub async fn disk(
    client: &mut ApiClient,
    server_id: &str,
    refresh: bool,
    offset: u32,
) -> Result<Value> {
    client
        .get(&format!(
            "/servers/{}/host/disk?refresh={}&offset={offset}",
            encode_segment(server_id),
            if refresh { "1" } else { "0" }
        ))
        .await
}

pub async fn browse(
    client: &mut ApiClient,
    server_id: &str,
    path: &str,
    refresh: bool,
    offset: u32,
) -> Result<Value> {
    if path.trim().is_empty() || path.len() > 1024 || path.chars().any(char::is_control) {
        bail!("Disk browse requires a valid host path without control characters.");
    }
    let path = percent_encoding::utf8_percent_encode(path, percent_encoding::NON_ALPHANUMERIC);
    client
        .get(&format!(
            "/servers/{}/host/disk/browse?path={path}&refresh={}&offset={offset}",
            encode_segment(server_id),
            if refresh { "1" } else { "0" }
        ))
        .await
}

pub async fn disk_metrics(client: &mut ApiClient, server_id: &str) -> Result<Value> {
    client
        .get(&format!(
            "/servers/{}/host/disk/metrics",
            encode_segment(server_id)
        ))
        .await
}
