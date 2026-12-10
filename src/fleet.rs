//! Client-side filtering for local and eligible multi-server inventory.

use serde_json::Value;

/// Pro capabilities require both a Pro-capable compiled runtime and a signed
/// Pro entitlement. Older APIs without runtime metadata remain compatible;
/// an explicit missing/mismatched runtime fails closed.
pub fn pro_runtime_available(snapshot: &Value) -> bool {
    let Some(entitlements) = snapshot.get("entitlements") else {
        return false;
    };
    let plan = entitlements
        .get("plan")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !matches!(plan, "pro" | "unrestricted") {
        return false;
    }

    match snapshot.get("runtime") {
        None => true,
        Some(runtime) => {
            runtime.get("source").and_then(Value::as_str) == Some("compiled")
                && matches!(
                    runtime.get("bundle").and_then(Value::as_str),
                    Some("pro") | Some("legacy-universal")
                )
        }
    }
}

/// A Pro plan does not automatically opt an operator into fleet management.
/// Remote VPS targeting is available only when the signed server-seat limit
/// actually permits more than the local host.
pub fn supports_multi_server(snapshot: &Value) -> bool {
    if !pro_runtime_available(snapshot) {
        return false;
    }
    let Some(servers) = snapshot.pointer("/entitlements/servers") else {
        return false;
    };
    servers.is_null() || servers.as_u64().is_some_and(|count| count > 1)
}

pub fn is_local_server(server: &Value) -> bool {
    server.get("is_local").and_then(Value::as_bool) == Some(true)
        || server.get("provider_id").and_then(Value::as_str) == Some("server-os-local")
}

/// Community and single-seat licenses see only their local VPS. Pro users with
/// multiple signed server seats can explicitly opt into remote inventory by
/// running a fleet-aware command or passing --server.
pub fn visible_servers(servers: Vec<Value>, multi_server: bool) -> Vec<Value> {
    if multi_server {
        servers
    } else {
        servers.into_iter().filter(is_local_server).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn license(plan: &str, servers: Value, bundle: &str) -> Value {
        json!({
            "entitlements": { "plan": plan, "servers": servers },
            "runtime": { "source": "compiled", "bundle": bundle }
        })
    }

    #[test]
    fn community_never_enables_multi_server_even_with_a_large_reported_limit() {
        assert!(!supports_multi_server(&license(
            "community",
            json!(10),
            "pro"
        )));
    }

    #[test]
    fn pro_requires_more_than_one_signed_server_seat() {
        assert!(!supports_multi_server(&license("pro", json!(1), "pro")));
        assert!(supports_multi_server(&license("pro", json!(3), "pro")));
        assert!(supports_multi_server(&license(
            "unrestricted",
            Value::Null,
            "pro"
        )));
    }

    #[test]
    fn community_runtime_does_not_expose_pro_or_fleet_features() {
        assert!(!pro_runtime_available(&license(
            "pro",
            json!(3),
            "community"
        )));
        assert!(!pro_runtime_available(&json!({
            "entitlements": { "plan": "pro", "servers": 3 },
            "runtime": { "source": "mismatch", "bundle": "unknown" }
        })));
    }

    #[test]
    fn older_api_without_runtime_metadata_uses_signed_entitlements() {
        assert!(supports_multi_server(&json!({
            "entitlements": { "plan": "pro", "servers": 3 }
        })));
    }

    #[test]
    fn single_server_mode_filters_remote_nodes_but_keeps_local_host() {
        let servers = vec![
            json!({ "id": "remote", "name": "Remote", "is_local": false }),
            json!({ "id": "local", "name": "Local", "is_local": true }),
        ];
        let visible = visible_servers(servers, false);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0]["id"], "local");
    }
}
