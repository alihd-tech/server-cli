use crate::{api::ApiClient, encode_segment, print_json};
use anyhow::{bail, Result};
use clap::ValueEnum;
use comfy_table::Table;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Engine {
    Mysql,
    Postgres,
    Redis,
    Mongodb,
}

impl Engine {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mysql => "mysql",
            Self::Postgres => "postgres",
            Self::Redis => "redis",
            Self::Mongodb => "mongodb",
        }
    }
}

pub async fn read(
    client: &mut ApiClient,
    server_id: &str,
    engine: Engine,
    action: &str,
    params: &[(&str, String)],
) -> Result<Value> {
    if !read_action_allowed(engine, action) {
        bail!(
            "The {action} read operation is not supported for {}.",
            engine.as_str()
        );
    }
    let query = params
        .iter()
        .map(|(key, value)| format!("{}={}", encode_query(key), encode_query(value)))
        .collect::<Vec<_>>()
        .join("&");
    let suffix = if query.is_empty() {
        String::new()
    } else {
        format!("?{query}")
    };
    client
        .get(&format!(
            "/servers/{}/database-services/{}/{}{}",
            encode_segment(server_id),
            engine.as_str(),
            action,
            suffix
        ))
        .await
}

pub async fn mutate(
    client: &mut ApiClient,
    server_id: &str,
    engine: Engine,
    action: &str,
    body: Value,
) -> Result<Value> {
    validate_mutation(engine, action, &body)?;
    client
        .post(
            &format!(
                "/servers/{}/database-services/{}/{}",
                encode_segment(server_id),
                engine.as_str(),
                action
            ),
            body,
        )
        .await
}

fn read_action_allowed(engine: Engine, action: &str) -> bool {
    match engine {
        Engine::Mysql => matches!(action, "info" | "databases" | "tables" | "backups"),
        Engine::Postgres => matches!(action, "info" | "databases" | "tables" | "backup-list"),
        Engine::Redis => matches!(action, "info" | "keys" | "get-key"),
        Engine::Mongodb => matches!(action, "info" | "databases" | "collections" | "backup-list"),
    }
}

fn valid_database_name(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_str).is_some_and(|name| {
        !name.is_empty()
            && name.len() <= 63
            && name
                .chars()
                .next()
                .is_some_and(|character| character.is_ascii_alphabetic())
            && name
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '_')
    })
}

fn valid_key(value: &Value) -> bool {
    value.get("key").and_then(Value::as_str).is_some_and(|key| {
        !key.is_empty()
            && key.len() <= 512
            && !key
                .chars()
                .any(|character| matches!(character, '\r' | '\n' | '\0'))
    })
}

fn validate_mutation(engine: Engine, action: &str, body: &Value) -> Result<()> {
    let valid = match (engine, action) {
        (Engine::Mysql, "create-database") => {
            valid_database_name(body, "name")
                && body
                    .get("charset")
                    .is_none_or(|value| matches!(value.as_str(), Some("utf8mb4" | "utf8")))
        }
        (Engine::Mysql, "drop-database") => {
            valid_database_name(body, "name")
                && body.get("confirm").and_then(Value::as_str) == Some("DROP")
        }
        (Engine::Postgres, "create-database") => {
            valid_database_name(body, "name")
                && body
                    .get("owner")
                    .is_none_or(|value| valid_database_name(&json!({ "name": value }), "name"))
        }
        (Engine::Postgres, "create-schema") => {
            valid_database_name(body, "database") && valid_database_name(body, "schema")
        }
        (Engine::Redis, "set-key") => {
            valid_key(body)
                && body
                    .get("value")
                    .and_then(Value::as_str)
                    .is_some_and(|value| value.len() <= 65_536)
                && body.get("ttl").is_none_or(|value| {
                    value
                        .as_u64()
                        .is_some_and(|ttl| (1..=31_536_000).contains(&ttl))
                })
                && body.get("createOnly").is_none_or(Value::is_boolean)
        }
        (Engine::Redis, "delete-key") => {
            valid_key(body) && body.get("confirm").and_then(Value::as_str) == Some("DELETE")
        }
        (Engine::Mongodb, "create-collection") => {
            valid_database_name(body, "database") && valid_database_name(body, "collection")
        }
        _ => false,
    };
    if !valid {
        bail!(
            "Unsupported or invalid {} database mutation '{action}'.",
            engine.as_str()
        );
    }
    Ok(())
}

fn encode_query(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC).to_string()
}

pub fn print_result(result: &Value, json_output: bool) {
    if json_output {
        print_json(result);
        return;
    }

    if let Some(items) = result.as_array() {
        if items.is_empty() {
            println!("No records found.");
            return;
        }
        let Some(first) = items.first().and_then(Value::as_object) else {
            println!(
                "{}",
                serde_json::to_string_pretty(result).unwrap_or_else(|_| "[]".into())
            );
            return;
        };
        let columns = first.keys().take(7).cloned().collect::<Vec<_>>();
        let mut table = Table::new();
        table.set_header(
            columns
                .iter()
                .map(|key| key.to_uppercase())
                .collect::<Vec<_>>(),
        );
        for item in items {
            table.add_row(
                columns
                    .iter()
                    .map(|key| {
                        item.get(key)
                            .map(|value| match value {
                                Value::Null => "—".to_owned(),
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            })
                            .unwrap_or_else(|| "—".into())
                    })
                    .collect::<Vec<_>>(),
            );
        }
        println!("{table}");
    } else if result.is_object() {
        println!(
            "{}",
            serde_json::to_string_pretty(result).unwrap_or_else(|_| "{}".into())
        );
    } else {
        println!("{result}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_routes_are_limited_to_existing_read_allowlists() {
        assert!(read_action_allowed(Engine::Mysql, "databases"));
        assert!(read_action_allowed(Engine::Postgres, "backup-list"));
        assert!(read_action_allowed(Engine::Redis, "keys"));
        assert!(read_action_allowed(Engine::Mongodb, "collections"));
        assert!(!read_action_allowed(Engine::Mysql, "query"));
        assert!(!read_action_allowed(Engine::Redis, "shell"));
    }

    #[test]
    fn mutation_validation_accepts_only_supported_strict_operations() {
        assert!(validate_mutation(
            Engine::Mysql,
            "create-database",
            &json!({"name":"store","charset":"utf8mb4"})
        )
        .is_ok());
        assert!(validate_mutation(
            Engine::Postgres,
            "create-schema",
            &json!({"database":"store","schema":"audit"})
        )
        .is_ok());
        assert!(validate_mutation(
            Engine::Redis,
            "set-key",
            &json!({"key":"cache:key","value":"ok","ttl":60})
        )
        .is_ok());
        assert!(validate_mutation(
            Engine::Mongodb,
            "create-collection",
            &json!({"database":"store","collection":"events"})
        )
        .is_ok());
        assert!(validate_mutation(
            Engine::Mysql,
            "drop-database",
            &json!({"name":"store","confirm":"DROP"})
        )
        .is_ok());
        assert!(
            validate_mutation(Engine::Mysql, "drop-database", &json!({"name":"store"})).is_err()
        );
        assert!(validate_mutation(
            Engine::Mysql,
            "query",
            &json!({"sql":"DROP DATABASE store"})
        )
        .is_err());
    }

    #[test]
    fn database_names_reject_injection() {
        assert!(!valid_database_name(&json!({"name":"../store"}), "name"));
        assert!(!valid_database_name(&json!({"name":"store-name"}), "name"));
        assert!(!valid_database_name(&json!({"name":"1store"}), "name"));
    }
}
