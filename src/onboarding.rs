use crate::{
    api::ApiClient,
    auth,
    config::{self, Config, ServerContext},
    credentials, fleet,
};
use anyhow::{Context as _, Result};
use dialoguer::Input;
use serde_json::Value;

pub async fn run(
    config: &mut Config,
    context_override: Option<&str>,
    url: Option<String>,
    email: Option<String>,
) -> Result<()> {
    let context_name = context_override
        .map(str::to_owned)
        .or_else(|| config.current_context.clone())
        .or_else(|| {
            if config.contexts.len() == 1 {
                config.contexts.keys().next().cloned()
            } else {
                None
            }
        })
        .unwrap_or_else(|| "default".to_owned());
    config::validate_context_name(&context_name)?;

    let previous = config.contexts.get(&context_name).cloned();
    let suggested_url = previous
        .as_ref()
        .map(|context| context.url.clone())
        .or_else(|| {
            config
                .current_context
                .as_ref()
                .and_then(|name| config.contexts.get(name))
                .map(|context| context.url.clone())
        });
    let entered_url = match url {
        Some(url) => url,
        None => match suggested_url {
            Some(default) => Input::<String>::new()
                .with_prompt("Server OS panel URL")
                .default(default)
                .interact_text()
                .context("Could not read the panel URL")?,
            None => Input::<String>::new()
                .with_prompt("Server OS panel URL")
                .interact_text()
                .context("Could not read the panel URL")?,
        },
    };
    let panel_url = config::normalize_base_url(&entered_url)?;

    let mut context = previous.clone().unwrap_or_else(|| ServerContext {
        url: panel_url.clone(),
        default_server_id: None,
    });
    if context.url != panel_url {
        context.default_server_id = None;
    }
    context.url = panel_url.clone();

    println!("Connecting to {panel_url}...");
    let user = auth::login(&context_name, &context, email).await?;
    let mut client = ApiClient::new(&context_name, &context)?;

    let license = match client.license_snapshot().await {
        Ok(snapshot) => Some(snapshot),
        Err(error) => {
            eprintln!(
                "Warning: signed license details could not be read; remote VPS features remain disabled: {error}"
            );
            None
        }
    };
    let multi_server = license.as_ref().is_some_and(fleet::supports_multi_server);

    let (servers, discovery_succeeded) = match crate::list_servers(&mut client).await {
        Ok((servers, _)) => (fleet::visible_servers(servers, multi_server), true),
        Err(error) => {
            eprintln!("Warning: sign-in succeeded, but VPS discovery failed: {error}");
            (Vec::new(), false)
        }
    };
    let selected = if discovery_succeeded {
        choose_default_server(&servers, context.default_server_id.as_deref())
    } else {
        None
    };
    if discovery_succeeded {
        context.default_server_id = selected
            .as_ref()
            .and_then(|server| server.get("id").and_then(Value::as_str))
            .map(str::to_owned);
    }

    config.contexts.insert(context_name.clone(), context);
    config.current_context = Some(context_name.clone());
    config::save(config).context("Signed in, but could not save the CLI connection settings")?;

    if let Some(previous) = previous.filter(|previous| previous.url != panel_url) {
        if let Err(error) = credentials::delete(&context_name, &previous.url) {
            eprintln!("Warning: the previous panel credential could not be removed from the OS keyring: {error}");
        }
    }

    println!();
    println!("Server OS CLI is ready.");
    let email = user
        .get("email")
        .and_then(Value::as_str)
        .unwrap_or("signed-in account");
    println!("Account: {email}");
    println!("Panel:   {panel_url}");
    if let Some(server) = selected {
        println!(
            "Default VPS: {} ({})",
            text(server.get("name")),
            text(server.get("id"))
        );
    } else if !discovery_succeeded || servers.is_empty() {
        println!("Default VPS: not discovered");
        println!(
            "Check the panel's server inventory and run serveros init again after enrollment."
        );
    } else {
        println!("Default VPS: not selected");
        println!(
            "Several VPS instances are available. Choose one with serveros servers use <name>."
        );
    }
    let plan = license
        .as_ref()
        .and_then(|snapshot| snapshot.pointer("/entitlements/plan"))
        .and_then(Value::as_str)
        .unwrap_or("unverified");
    println!("Plan: {plan}");
    if multi_server {
        println!("Fleet management: available, optional. This CLI will keep using the default VPS unless you explicitly select another.");
    } else {
        println!(
            "Mode: single VPS. The local VPS is selected automatically; no fleet setup is needed."
        );
    }
    println!();
    println!("Try serveros status to inspect your VPS.");
    println!("Run serveros --help to see available commands.");
    Ok(())
}

fn choose_default_server(servers: &[Value], existing_id: Option<&str>) -> Option<Value> {
    if let Some(existing_id) = existing_id {
        if let Some(server) = servers
            .iter()
            .find(|server| server.get("id").and_then(Value::as_str) == Some(existing_id))
        {
            return Some(server.clone());
        }
    }
    servers
        .iter()
        .find(|server| fleet::is_local_server(server))
        .cloned()
        .or_else(|| (servers.len() == 1).then(|| servers[0].clone()))
}

fn text(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("unknown")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn setup_prefers_local_vps_over_remote_nodes() {
        let servers = vec![
            json!({ "id": "remote", "name": "Remote", "is_local": false }),
            json!({ "id": "local", "name": "Local", "is_local": true }),
        ];
        assert_eq!(
            choose_default_server(&servers, None).unwrap()["id"],
            "local"
        );
    }

    #[test]
    fn setup_preserves_a_valid_explicit_default_for_fleet_users() {
        let servers = vec![
            json!({ "id": "local", "name": "Local", "is_local": true }),
            json!({ "id": "remote", "name": "Remote", "is_local": false }),
        ];
        assert_eq!(
            choose_default_server(&servers, Some("remote")).unwrap()["id"],
            "remote"
        );
    }

    #[test]
    fn setup_uses_the_only_available_server_when_no_local_record_exists() {
        let servers = vec![json!({ "id": "one", "name": "One" })];
        assert_eq!(choose_default_server(&servers, None).unwrap()["id"], "one");
    }

    #[test]
    fn setup_does_not_guess_between_multiple_remote_servers() {
        let servers = vec![
            json!({ "id": "one", "name": "One" }),
            json!({ "id": "two", "name": "Two" }),
        ];
        assert!(choose_default_server(&servers, None).is_none());
    }
}
