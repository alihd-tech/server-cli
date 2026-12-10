use crate::{api::ApiClient, encode_segment, value_string};
use anyhow::{bail, Context as _, Result};
use comfy_table::Table;
use serde_json::{json, Value};

pub async fn list(client: &mut ApiClient, server_id: &str) -> Result<(Vec<Value>, u64)> {
    let mut all = Vec::new();
    let mut page = 1_u64;

    let (all, total) = loop {
        let response = client
            .get(&format!(
                "/servers/{}/applications?limit=100&page={page}",
                encode_segment(server_id)
            ))
            .await?;
        let items = response
            .get("items")
            .and_then(Value::as_array)
            .context("The Server OS API returned an invalid application inventory")?;
        let count = items.len();
        let page_total = response
            .get("total")
            .and_then(Value::as_u64)
            .unwrap_or(count as u64);
        all.extend(items.iter().cloned());

        if all.len() as u64 >= page_total || count == 0 {
            break (all, page_total);
        }
        page += 1;
        if page > 1_000 {
            bail!("Application inventory exceeded the CLI pagination safety limit.");
        }
    };

    Ok((all, total))
}

pub fn find(items: &[Value], selector: &str) -> Option<Value> {
    items
        .iter()
        .find(|application| {
            value_string(application, "id") == selector
                || value_string(application, "name").eq_ignore_ascii_case(selector)
        })
        .cloned()
}

pub async fn resolve(client: &mut ApiClient, server_id: &str, selector: &str) -> Result<Value> {
    let (items, _) = list(client, server_id).await?;
    find(&items, selector)
        .with_context(|| format!("No application named or identified by '{selector}' exists on the selected server. Run serveros apps list."))
}

pub async fn show(client: &mut ApiClient, application_id: &str) -> Result<Value> {
    client
        .get(&format!("/applications/{}", encode_segment(application_id)))
        .await
}

pub async fn logs(client: &mut ApiClient, application_id: &str, lines: u16) -> Result<Value> {
    let lines = lines.clamp(1, 1_000);
    client
        .get(&format!(
            "/applications/{}/logs?lines={lines}",
            encode_segment(application_id)
        ))
        .await
}

pub async fn action(client: &mut ApiClient, application_id: &str, action: &str) -> Result<Value> {
    if !matches!(action, "start" | "stop" | "restart") {
        bail!("Unsupported application action '{action}'.");
    }
    client
        .post(
            &format!(
                "/applications/{}/{}",
                encode_segment(application_id),
                action
            ),
            json!({}),
        )
        .await
}

pub async fn deploy(
    client: &mut ApiClient,
    application_id: &str,
    version: &str,
    migration_backup: Option<(&str, &str, &str)>,
) -> Result<Value> {
    let version = version.trim();
    if !valid_deployment_version(version) {
        bail!("Deployment versions may contain only letters, numbers, dots, underscores and hyphens (1–128 characters).");
    }

    let mut body = json!({ "version": version });
    if let Some((provider, database, backup_id)) = migration_backup {
        if !matches!(provider, "mysql" | "postgresql") {
            bail!("Migration backup provider must be mysql or postgresql.");
        }
        body["migration_backup"] = json!({
            "provider": provider,
            "database": database,
            "backupId": backup_id
        });
    }

    client
        .post(
            &format!("/applications/{}/deploy", encode_segment(application_id)),
            body,
        )
        .await
}

pub fn valid_deployment_version(version: &str) -> bool {
    let version = version.trim();
    !version.is_empty()
        && version.len() <= 128
        && version.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
}

pub fn print_table(items: &[Value], total: u64) {
    if items.is_empty() {
        println!("No applications found on this server.");
        return;
    }

    let mut table = Table::new();
    table.set_header(vec![
        "APPLICATION",
        "ID",
        "RUNTIME",
        "STATUS",
        "HEALTH",
        "PORT",
    ]);
    for application in items {
        let runtime = match value_string(application, "framework") {
            value if value != "—" => value,
            _ => value_string(application, "type"),
        };
        let port = value_string(application, "host_port");
        table.add_row(vec![
            value_string(application, "name"),
            value_string(application, "id"),
            runtime,
            value_string(application, "status"),
            value_string(application, "health_status"),
            port,
        ]);
    }
    println!("{table}");
    println!("{} application(s) shown", total);
}

pub fn print_details(application: &Value) {
    for (label, key) in [
        ("Name", "name"),
        ("ID", "id"),
        ("Server", "server_name"),
        ("Runtime", "type"),
        ("Framework", "framework"),
        ("Status", "status"),
        ("Desired state", "desired_state"),
        ("Observed state", "observed_state"),
        ("Health", "health_status"),
        ("Source", "source_kind"),
        ("Branch", "git_branch"),
        ("Host port", "host_port"),
        ("Container port", "container_port"),
        ("Last deployed", "last_deployed_at"),
    ] {
        println!("{label:<18} {}", value_string(application, key));
    }
    if let Some(routes) = application
        .get("configured_routes")
        .and_then(Value::as_array)
    {
        if !routes.is_empty() {
            println!("Routes");
            for route in routes {
                println!(
                    "  {}{}  [{}]",
                    value_string(route, "hostname"),
                    value_string(route, "path_prefix"),
                    value_string(route, "status")
                );
            }
        }
    }
    if let Some(deployment) = application
        .get("latest_deployment")
        .filter(|value| !value.is_null())
    {
        println!("Latest deployment");
        println!("  Version: {}", value_string(deployment, "version"));
        println!("  Status:  {}", value_string(deployment, "status"));
        println!("  ID:      {}", value_string(deployment, "id"));
    }
}

pub fn print_logs(payload: &Value) {
    if payload.get("missing").and_then(Value::as_bool) == Some(true) {
        println!("This application has no deployed runtime container yet.");
        return;
    }

    let stdout = payload.get("stdout").and_then(Value::as_str).unwrap_or("");
    let stderr = payload.get("stderr").and_then(Value::as_str).unwrap_or("");
    if stdout.is_empty() && stderr.is_empty() {
        println!("No application log output was returned.");
        return;
    }
    if !stdout.is_empty() {
        print!("{stdout}");
        if !stdout.ends_with('\n') {
            println!();
        }
    }
    if !stderr.is_empty() {
        eprintln!("{stderr}");
        if !stderr.ends_with('\n') {
            eprintln!();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_lookup_accepts_id_and_case_insensitive_name() {
        let items = vec![json!({ "id": "app-01", "name": "Storefront" })];
        assert!(find(&items, "app-01").is_some());
        assert!(find(&items, "STOREFRONT").is_some());
        assert!(find(&items, "unknown").is_none());
    }

    #[test]
    fn deployment_version_validation_rejects_unsafe_values() {
        for version in ["../latest", "release tag", "", "bad;command"] {
            assert!(!valid_deployment_version(version), "{version}");
        }
        assert!(valid_deployment_version("v1.2.3"));
        assert!(valid_deployment_version("release-2026_11"));
    }
}
