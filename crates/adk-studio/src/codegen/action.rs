//! Action node configuration → `adk_action::ActionNodeConfig`.
//!
//! The value of v2's fourteen config panels was the field set; the cost was that
//! nothing checked the fields against what the runtime accepts. `ActionNodeConfig`
//! is a serde tagged union whose variants carry required, nested types, so a
//! partial map is not a valid configuration.
//!
//! This crate depends on `adk-action`, so the document is validated **here**,
//! against the real type, at generate time. An action whose configuration does
//! not deserialise becomes a design-time finding rather than a project that
//! starts and then dies.

use crate::schema::NodeSchema;
use serde_json::{Map, Value, json};

/// Why an action could not be configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionProblem {
    pub node: String,
    pub action: String,
    pub reason: String,
}

fn get(n: &NodeSchema, key: &str, fallback: &str) -> String {
    n.setting(key).unwrap_or(fallback).to_string()
}

fn num(n: &NodeSchema, key: &str, fallback: u64) -> u64 {
    n.setting(key)
        .and_then(|v| v.parse().ok())
        .unwrap_or(fallback)
}

fn flag(n: &NodeSchema, key: &str) -> bool {
    n.setting(key) == Some("true")
}

/// `name=value` per line, as the key-value fields store it.
fn pairs(raw: Option<&str>) -> Map<String, Value> {
    let mut out = Map::new();
    for line in raw.unwrap_or("").lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_string(), json!(v.trim()));
        }
    }
    out
}

/// Properties every action shares.
///
/// The required substructures are spelled out because `StandardProperties` makes
/// `errorHandling`, `tracing`, `callbacks`, `execution` and `mapping` mandatory.
/// Omitting any of them fails deserialisation — which is how a missing
/// `callbacks` was found here rather than at a customer's first run.
fn standard(n: &NodeSchema) -> Value {
    let mut error_handling = json!({ "mode": get(n, "error_mode", "stop") });
    if let Some(c) = n.setting("retry_count") {
        error_handling["retryCount"] = json!(c.parse::<u32>().unwrap_or(0));
    }
    if let Some(d) = n.setting("retry_delay") {
        error_handling["retryDelay"] = json!(d.parse::<u64>().unwrap_or(0));
    }
    if let Some(f) = n.setting("fallback_value") {
        error_handling["fallbackValue"] = json!(f);
    }

    let mut callbacks = Map::new();
    for (field, key) in [
        ("on_start", "onStart"),
        ("on_complete", "onComplete"),
        ("on_error", "onError"),
    ] {
        if let Some(v) = n.setting(field) {
            callbacks.insert(key.to_string(), json!(v));
        }
    }

    let mut execution = json!({ "timeout": num(n, "timeout", 30) });
    if let Some(c) = n.setting("skip_condition") {
        execution["condition"] = json!(c);
    }

    let mut mapping = json!({ "outputKey": get(n, "output_key", "") });
    if let Some(m) = n.setting("input_mapping") {
        // A single path is the common case; the runtime takes a map.
        mapping["inputMapping"] = json!({ "input": m });
    }

    let mut v = json!({
        "id": n.id,
        "name": n.label,
        "errorHandling": error_handling,
        "tracing": {
            "enabled": flag(n, "enable_tracing"),
            "logLevel": get(n, "log_level", "info"),
        },
        "callbacks": Value::Object(callbacks),
        "execution": execution,
        "mapping": mapping,
    });
    if let Some(d) = n.setting("description") {
        v["description"] = json!(d);
    }
    v
}

/// Build the tagged document for one action node.
///
/// Only the types whose contract has been established are mapped. An unmapped
/// type reports itself rather than emitting a guess — a configuration that
/// deserialises into the wrong shape is worse than one that refuses.
pub fn document(n: &NodeSchema, action: &str) -> Result<Value, ActionProblem> {
    let mut doc = standard(n);
    let obj = doc.as_object_mut().expect("standard is an object");

    match action {
        "http" => {
            obj.insert("type".into(), json!("http"));
            obj.insert(
                "method".into(),
                json!(get(n, "method", "GET").to_uppercase()),
            );
            obj.insert("url".into(), json!(get(n, "url", "")));
            obj.insert("headers".into(), Value::Object(pairs(n.setting("headers"))));
            obj.insert("auth".into(), http_auth(n));
            obj.insert("body".into(), http_body(n));
            let mut response = json!({ "type": get(n, "response_type", "json") });
            if let Some(sv) = n.setting("status_validation") {
                response["statusValidation"] = json!(sv);
            }
            obj.insert("response".into(), response);
            if flag(n, "rate_limit") {
                obj.insert(
                    "rateLimit".into(),
                    json!({
                        "maxRequests": num(n, "rate_requests", 60),
                        "windowMs": num(n, "rate_window", 60) * 1000,
                    }),
                );
            }
        }
        "trigger" => {
            obj.insert("type".into(), json!("trigger"));
            // The runtime calls the scheduled variant `schedule`, not `cron`.
            obj.insert(
                "triggerType".into(),
                json!(match get(n, "mode", "manual").as_str() {
                    "cron" | "schedule" => "schedule",
                    "webhook" => "webhook",
                    "event" => "event",
                    _ => "manual",
                }),
            );
        }
        "set" => {
            obj.insert("type".into(), json!("set"));
            obj.insert("mode".into(), json!(get(n, "mode", "set")));
            // `key=value` lines become the runtime's Variable list.
            let vars: Vec<Value> = pairs(n.setting("values"))
                .into_iter()
                .map(|(k, v)| json!({ "key": k, "value": v }))
                .collect();
            obj.insert("variables".into(), json!(vars));
        }
        "transform" => {
            obj.insert("type".into(), json!("transform"));
            obj.insert(
                "transformType".into(),
                json!(get(n, "transform_type", "jsonpath")),
            );
        }
        "switch" => {
            obj.insert("type".into(), json!("switch"));
            obj.insert(
                "evaluationMode".into(),
                json!(get(n, "evaluation_mode", "first_match")),
            );
            obj.insert(
                "conditions".into(),
                json!([{
                    "id": format!("{}_c0", n.id),
                    "name": get(n, "output_port", "branch"),
                    "expression": {
                        "field": get(n, "field", ""),
                        "operator": get(n, "operator", "eq"),
                        "value": get(n, "value", ""),
                    },
                    "outputPort": get(n, "output_port", "branch"),
                }]),
            );
        }
        "loop" => {
            obj.insert("type".into(), json!("loop"));
            obj.insert(
                "loopType".into(),
                json!(match get(n, "mode", "array").as_str() {
                    "count" | "times" => "times",
                    "condition" | "while" => "while",
                    _ => "for_each",
                }),
            );
        }
        "merge" => {
            obj.insert("type".into(), json!("merge"));
            // Mode and strategy are separate questions: how long to wait, and
            // how to combine what arrived.
            obj.insert(
                "mode".into(),
                json!(match get(n, "strategy", "all").as_str() {
                    "any" | "first" => "wait_any",
                    "n" | "wait_n" => "wait_n",
                    _ => "wait_all",
                }),
            );
            obj.insert(
                "combineStrategy".into(),
                json!(match get(n, "strategy", "all").as_str() {
                    "concat" => "array",
                    "first" => "first",
                    _ => "object",
                }),
            );
        }
        "wait" => {
            obj.insert("type".into(), json!("wait"));
            obj.insert(
                "waitType".into(),
                json!(match get(n, "mode", "duration").as_str() {
                    "timestamp" | "until" => "until",
                    "condition" => "condition",
                    "callback" | "webhook" => "webhook",
                    _ => "fixed",
                }),
            );
        }
        "code" => {
            obj.insert("type".into(), json!("code"));
            // The runtime supports Rust, JavaScript and TypeScript. Python is
            // not a CodeLanguage variant, whatever the old panel offered.
            let lang = match get(n, "language", "rust").as_str() {
                "rust" | "rs" => "rust",
                "javascript" | "js" => "javascript",
                "typescript" | "ts" => "typescript",
                other => {
                    return Err(ActionProblem {
                        node: n.id.clone(),
                        action: "code".into(),
                        reason: format!(
                            "`{other}` is not a language the runtime runs; it accepts rust, \
                             javascript or typescript."
                        ),
                    });
                }
            };
            obj.insert("language".into(), json!(lang));
            obj.insert("code".into(), json!(get(n, "source", "")));
        }
        "database" => {
            obj.insert("type".into(), json!("database"));
            let db = match get(n, "provider", "postgres").as_str() {
                // The runtime spells it `postgresql`.
                "postgres" | "postgresql" => "postgresql",
                "mysql" => "mysql",
                "sqlite" => "sqlite",
                "mongodb" | "mongo" => "mongodb",
                "redis" => "redis",
                other => {
                    return Err(ActionProblem {
                        node: n.id.clone(),
                        action: "database".into(),
                        reason: format!("`{other}` is not a database the runtime supports."),
                    });
                }
            };
            let mut conn = json!({ "databaseType": db });
            if let Some(c) = n.setting("connection") {
                conn["connectionString"] = json!(c);
            }
            if let Some(c) = n.setting("credential_ref") {
                conn["credentialRef"] = json!(c);
            }
            obj.insert("connection".into(), conn);
        }
        "email" => {
            obj.insert("type".into(), json!("email"));
            // The runtime calls the reading mode `monitor`.
            obj.insert(
                "mode".into(),
                json!(match get(n, "mode", "send").as_str() {
                    "read" | "monitor" => "monitor",
                    _ => "send",
                }),
            );
        }
        "notification" => {
            obj.insert("type".into(), json!("notification"));
            obj.insert(
                "notificationChannel".into(),
                json!(get(n, "channel", "slack")),
            );
            obj.insert("webhookUrl".into(), json!(get(n, "webhook_url", "")));
            let mut msg = json!({ "text": get(n, "message", "") });
            for (field, key) in [
                ("format", "format"),
                ("username", "username"),
                ("icon_url", "iconUrl"),
                ("target_channel", "channel"),
            ] {
                if let Some(v) = n.setting(field) {
                    msg[key] = json!(v);
                }
            }
            obj.insert("message".into(), msg);
        }
        "rss" => {
            obj.insert("type".into(), json!("rss"));
            obj.insert("feedUrl".into(), json!(get(n, "feed_url", "")));
        }
        "file" => {
            obj.insert("type".into(), json!("file"));
            // There is no `move`; it is a read then a write.
            let op =
                match get(n, "operation", "read").as_str() {
                    "write" => "write",
                    "delete" => "delete",
                    "list" => "list",
                    "move" => return Err(ActionProblem {
                        node: n.id.clone(),
                        action: "file".into(),
                        reason:
                            "the runtime has no move operation; express it as a read then a write."
                                .into(),
                    }),
                    _ => "read",
                };
            obj.insert("operation".into(), json!(op));
        }
        other => {
            return Err(ActionProblem {
                node: n.id.clone(),
                action: other.to_string(),
                reason: format!("`{other}` is not one of the fourteen action types."),
            });
        }
    }
    Ok(doc)
}

fn http_auth(n: &NodeSchema) -> Value {
    match n.setting("auth_type").unwrap_or("none") {
        "bearer" => json!({ "type": "bearer", "token": get(n, "bearer_token", "") }),
        "basic" => json!({
            "type": "basic",
            "username": get(n, "username", ""),
            "password": get(n, "password", ""),
        }),
        "api_key" => json!({
            "type": "api_key",
            "header": get(n, "api_key_name", "X-API-Key"),
            "value": get(n, "api_key_value", ""),
        }),
        _ => json!({ "type": "none" }),
    }
}

fn http_body(n: &NodeSchema) -> Value {
    match n.setting("body_type").unwrap_or("none") {
        "json" => {
            // A body that is not valid JSON is carried as a string rather than
            // silently dropped, so the failure is visible in the project.
            let raw = get(n, "body", "{}");
            let data: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
            json!({ "type": "json", "data": data })
        }
        "form" => json!({ "type": "form", "fields": Value::Object(pairs(n.setting("body"))) }),
        "raw" => json!({
            "type": "raw",
            "content": get(n, "body", ""),
            "content_type": get(n, "content_type", "text/plain"),
        }),
        _ => json!({ "type": "none" }),
    }
}

/// Validate against the runtime's own type. This is the whole point: the check
/// happens where it can still be fixed.
pub fn validate(n: &NodeSchema, action: &str) -> Result<String, ActionProblem> {
    let doc = document(n, action)?;
    match serde_json::from_value::<adk_action::ActionNodeConfig>(doc.clone()) {
        Ok(_) => Ok(serde_json::to_string(&doc).expect("json")),
        Err(e) => Err(ActionProblem {
            node: n.id.clone(),
            action: action.to_string(),
            reason: format!("configuration does not match what the runtime accepts: {e}"),
        }),
    }
}
