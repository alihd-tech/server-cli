use crate::{api::ApiClient, print_json, value_string};
use anyhow::{bail, Context as _, Result};
use clap::ValueEnum;
use comfy_table::Table;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum LogLevel {
    All,
    Error,
    Warn,
    Info,
    Debug,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
            Self::Debug => "debug",
        }
    }
}

pub fn parse_source(value: &str) -> Result<Value> {
    let (kind, name) = value
        .split_once(':')
        .context("Log sources must use the form container:<name> or journal:<unit>.")?;
    let kind = kind.trim();
    let name = name.trim();
    if !matches!(kind, "container" | "journal") || name.is_empty() || name.len() > 160 {
        bail!("Invalid log source '{value}'. Use container:<name> or journal:<unit>.");
    }
    if !name.chars().all(|character| {
        character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '@' | ':' | '-')
    }) {
        bail!("Log source names may contain only letters, numbers, underscores, dots, @, colons and hyphens.");
    }
    Ok(json!({ "kind": kind, "name": name }))
}

pub async fn sources(client: &mut ApiClient) -> Result<Vec<Value>> {
    let response = client.get("/logs/sources").await?;
    response
        .as_array()
        .cloned()
        .context("The Server OS API returned an invalid log source inventory")
}

pub struct QueryOptions<'a> {
    pub requested_sources: &'a [String],
    pub filter: Option<&'a str>,
    pub level: LogLevel,
    pub regex: bool,
    pub line_cap: u16,
    pub since: Option<&'a str>,
    pub until: Option<&'a str>,
}

pub async fn query(client: &mut ApiClient, options: QueryOptions<'_>) -> Result<Value> {
    let QueryOptions {
        requested_sources,
        filter,
        level,
        regex,
        line_cap,
        since,
        until,
    } = options;
    let sources = if requested_sources.is_empty() {
        let available = sources(client).await?;
        if available.len() > 10 {
            bail!("This host exposes {} log sources. Select up to 10 with repeated --source container:<name> or --source journal:<unit>.", available.len());
        }
        available
            .iter()
            .map(|source| {
                json!({
                    "kind": value_string(source, "kind"),
                    "name": value_string(source, "name")
                })
            })
            .collect::<Vec<_>>()
    } else {
        requested_sources
            .iter()
            .map(|source| parse_source(source))
            .collect::<Result<Vec<_>>>()?
    };

    if sources.is_empty() {
        bail!("No log sources are available. Run serveros logs sources.");
    }
    if sources.len() > 10 {
        bail!("A log query can include at most 10 sources.");
    }

    let body = query_body(sources, filter, level, regex, line_cap, since, until);
    client.post("/logs/query", body).await
}

fn query_body(
    sources: Vec<Value>,
    filter: Option<&str>,
    level: LogLevel,
    regex: bool,
    line_cap: u16,
    since: Option<&str>,
    until: Option<&str>,
) -> Value {
    let mut body = json!({
        "sources": sources,
        "regex": regex,
        "level": level.as_str(),
        "line_cap": line_cap.clamp(1, 5_000),
    });
    // The API accepts omitted optional strings, but rejects explicit nulls.
    for (key, value) in [("filter", filter), ("since", since), ("until", until)] {
        if let Some(value) = value {
            body[key] = json!(value);
        }
    }
    body
}

pub fn print_sources(items: &[Value]) {
    if items.is_empty() {
        println!("No log sources found.");
        return;
    }
    let mut table = Table::new();
    table.set_header(vec!["KIND", "NAME", "DETAIL"]);
    for source in items {
        table.add_row(vec![
            value_string(source, "kind"),
            value_string(source, "name"),
            value_string(source, "detail"),
        ]);
    }
    println!("{table}");
}

pub fn print_query(result: &Value) {
    let entries = result.get("entries").and_then(Value::as_array);
    if let Some(entries) = entries {
        for entry in entries {
            println!(
                "[{}] {}: {}",
                value_string(entry, "kind"),
                value_string(entry, "source"),
                value_string(entry, "line")
            );
        }
    }

    if let Some(errors) = result.get("errors").and_then(Value::as_array) {
        for error in errors {
            eprintln!(
                "warning: {}: {}",
                value_string(error, "source"),
                value_string(error, "error")
            );
        }
    }

    println!(
        "{} matching line(s), {} returned{}",
        value_string(result, "matched"),
        value_string(result, "returned"),
        if result.get("truncated").and_then(Value::as_bool) == Some(true) {
            " (truncated)"
        } else {
            ""
        }
    );
}

pub fn print_result(result: &Value, json_output: bool) {
    if json_output {
        print_json(result);
    } else {
        print_query(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_container_and_journal_sources() {
        assert_eq!(
            parse_source("container:api").unwrap(),
            json!({"kind":"container","name":"api"})
        );
        assert_eq!(
            parse_source("journal:sshd.service").unwrap(),
            json!({"kind":"journal","name":"sshd.service"})
        );
        assert_eq!(
            parse_source("container:registry:5000").unwrap()["name"],
            "registry:5000"
        );
    }

    #[test]
    fn log_query_omits_absent_optional_strings() {
        let sources = vec![parse_source("container:api").unwrap()];
        let body = query_body(sources.clone(), None, LogLevel::All, false, 200, None, None);
        assert_eq!(
            body,
            json!({
                "sources": sources, "regex": false, "level": "all", "line_cap": 200
            })
        );

        let since = "2026-11-25T00:00:00Z";
        let until = "2026-11-25T01:00:00Z";
        let body = query_body(
            sources,
            Some("error"),
            LogLevel::Error,
            true,
            300,
            Some(since),
            Some(until),
        );
        assert_eq!(body["filter"], "error");
        assert_eq!(body["since"], since);
        assert_eq!(body["until"], until);
    }

    #[test]
    fn rejects_invalid_log_source_names() {
        assert!(parse_source("docker:api").is_err());
        assert!(parse_source("journal:").is_err());
        assert!(parse_source("container:../secret").is_err());
    }
}
