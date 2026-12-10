use crate::{api::ApiClient, encode_segment, value_string};
use anyhow::{bail, Context as _, Result};
use comfy_table::Table;
use serde_json::{json, Value};

pub async fn list(client: &mut ApiClient, server_id: &str) -> Result<Vec<Value>> {
    let response = client
        .get(&format!("/servers/{}/services", encode_segment(server_id)))
        .await?;
    response
        .as_array()
        .cloned()
        .context("The Server OS API returned an invalid system service inventory")
}

pub fn find(items: &[Value], selector: &str) -> Option<Value> {
    items
        .iter()
        .find(|service| {
            value_string(service, "unit") == selector
                || value_string(service, "description").eq_ignore_ascii_case(selector)
        })
        .cloned()
}

pub async fn action(
    client: &mut ApiClient,
    server_id: &str,
    unit: &str,
    action: &str,
) -> Result<Value> {
    if !matches!(action, "start" | "stop" | "restart" | "reload") {
        bail!("Unsupported system service action '{action}'.");
    }
    client
        .post(
            &format!(
                "/servers/{}/services/{}/{}",
                encode_segment(server_id),
                encode_segment(unit),
                action
            ),
            json!({}),
        )
        .await
}

pub async fn logs(client: &mut ApiClient, server_id: &str, unit: &str) -> Result<Value> {
    client
        .get(&format!(
            "/servers/{}/services/{}/logs",
            encode_segment(server_id),
            encode_segment(unit)
        ))
        .await
}

pub fn print_table(items: &[Value]) {
    if items.is_empty() {
        println!("No system services found.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec!["UNIT", "LOAD", "ACTIVE", "SUB", "DESCRIPTION"]);
    for service in items {
        table.add_row(vec![
            value_string(service, "unit"),
            value_string(service, "load"),
            value_string(service, "active"),
            value_string(service, "sub"),
            value_string(service, "description"),
        ]);
    }
    println!("{table}");
}

pub fn print_details(service: &Value) {
    for (label, key) in [
        ("Unit", "unit"),
        ("Load", "load"),
        ("Active", "active"),
        ("Sub-state", "sub"),
        ("Description", "description"),
    ] {
        println!("{label:<18} {}", value_string(service, key));
    }
}

pub fn print_logs(payload: &Value) {
    if let Some(output) = payload.as_str() {
        print!("{output}");
        if !output.ends_with('\n') {
            println!();
        }
    } else if let Some(output) = payload.get("output").and_then(Value::as_str) {
        print!("{output}");
        if !output.ends_with('\n') {
            println!();
        }
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(payload).unwrap_or_else(|_| "{}".into())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_lookup_matches_unit_and_description() {
        let items = vec![json!({
            "unit": "nginx.service",
            "description": "A high performance web server"
        })];
        assert!(find(&items, "nginx.service").is_some());
        assert!(find(&items, "a HIGH PERFORMANCE WEB SERVER").is_some());
        assert!(find(&items, "unknown").is_none());
    }
}
