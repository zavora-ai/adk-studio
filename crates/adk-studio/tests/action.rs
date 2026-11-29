//! Action configuration is validated against `adk_action::ActionNodeConfig`
//! itself, at generate time. A shape the runtime would reject must never reach
//! a generated project.

use adk_studio::codegen::action::{document, validate};
use adk_studio::schema::{NodeKind, NodeSchema};
use std::collections::BTreeMap;

fn node(action: &str, pairs: &[(&str, &str)]) -> NodeSchema {
    let mut config = BTreeMap::new();
    for (k, v) in pairs {
        config.insert(k.to_string(), v.to_string());
    }
    NodeSchema {
        id: "fetch".into(),
        label: "Fetch".into(),
        kind: NodeKind::Action {
            action: action.into(),
        },
        ports: Vec::new(),
        config,
        position: (0.0, 0.0),
    }
}

#[test]
fn a_configured_http_node_deserialises_into_the_runtime_type() {
    let n = node(
        "http",
        &[
            ("method", "post"),
            ("url", "https://api.example.com/leads"),
            ("headers", "X-Trace=1\nAccept=application/json"),
            ("auth_type", "bearer"),
            ("bearer_token", "{{TOKEN}}"),
            ("body_type", "json"),
            ("body", r#"{"q":"acme"}"#),
            ("response_type", "json"),
        ],
    );
    let json = validate(&n, "http").expect("must match the runtime type");
    assert!(
        json.contains("\"method\":\"POST\""),
        "method is upper-cased: {json}"
    );
    assert!(json.contains("\"type\":\"bearer\""), "{json}");
    assert!(
        json.contains("\"X-Trace\":\"1\""),
        "key=value lines become a map: {json}"
    );
}

#[test]
fn every_auth_style_validates() {
    for (kind, extra) in [
        ("none", vec![]),
        ("bearer", vec![("bearer_token", "t")]),
        ("basic", vec![("username", "u"), ("password", "p")]),
        (
            "api_key",
            vec![("api_key_name", "X-Key"), ("api_key_value", "v")],
        ),
    ] {
        let mut pairs = vec![("url", "https://x"), ("auth_type", kind)];
        pairs.extend(extra);
        validate(&node("http", &pairs), "http")
            .unwrap_or_else(|e| panic!("auth `{kind}` should validate: {}", e.reason));
    }
}

#[test]
fn every_body_style_validates() {
    for (kind, body) in [
        ("none", ""),
        ("json", r#"{"a":1}"#),
        ("form", "a=1\nb=2"),
        ("raw", "hello"),
    ] {
        validate(
            &node(
                "http",
                &[("url", "https://x"), ("body_type", kind), ("body", body)],
            ),
            "http",
        )
        .unwrap_or_else(|e| panic!("body `{kind}` should validate: {}", e.reason));
    }
}

#[test]
fn a_json_body_that_is_not_json_is_carried_not_dropped() {
    let n = node(
        "http",
        &[
            ("url", "https://x"),
            ("body_type", "json"),
            ("body", "not json at all"),
        ],
    );
    let doc = document(&n, "http").expect("builds");
    // Silently dropping it would hide the mistake until the run.
    assert_eq!(doc["body"]["data"], "not json at all");
    validate(&n, "http").expect("still a valid document");
}

#[test]
fn standard_properties_carry_the_common_fields() {
    let n = node(
        "http",
        &[
            ("url", "https://x"),
            ("description", "Fetches the company"),
            ("error_mode", "continue"),
            ("retry_count", "3"),
            ("log_level", "debug"),
            ("enable_tracing", "true"),
        ],
    );
    let doc = document(&n, "http").expect("builds");
    assert_eq!(doc["description"], "Fetches the company");
    assert_eq!(doc["errorHandling"]["mode"], "continue");
    assert_eq!(doc["errorHandling"]["retryCount"], 3);
    assert_eq!(doc["tracing"]["enabled"], true);
    assert_eq!(doc["tracing"]["logLevel"], "debug");
    validate(&n, "http").expect("validates");
}

#[test]
fn rate_limiting_is_only_emitted_when_enabled() {
    let off = document(&node("http", &[("url", "https://x")]), "http").unwrap();
    assert!(off.get("rateLimit").is_none());

    let on = document(
        &node(
            "http",
            &[
                ("url", "https://x"),
                ("rate_limit", "true"),
                ("rate_requests", "10"),
                ("rate_window", "30"),
            ],
        ),
        "http",
    )
    .unwrap();
    assert_eq!(on["rateLimit"]["maxRequests"], 10);
    assert_eq!(
        on["rateLimit"]["windowMs"], 30000,
        "seconds are converted to ms"
    );
}

/// A type outside the fourteen says so instead of guessing.
#[test]
fn a_type_outside_the_fourteen_is_refused() {
    let problem =
        validate(&node("teleport", &[]), "teleport").expect_err("there is no teleport action");
    assert_eq!(problem.action, "teleport");
    assert!(
        problem.reason.contains("fourteen action types"),
        "names the closed set: {}",
        problem.reason
    );
}

/// Every one of the fourteen types must produce a document the runtime accepts.
/// This is the test that makes the parity claim real rather than asserted.
#[test]
fn all_fourteen_action_types_validate() {
    let cases: &[(&str, &[(&str, &str)])] = &[
        ("trigger", &[("mode", "cron"), ("cron", "0 9 * * 1-5")]),
        ("http", &[("url", "https://x"), ("method", "GET")]),
        ("set", &[("values", "company=Acme\nscore=0.8")]),
        (
            "transform",
            &[("transform_type", "jsonpath"), ("expression", "$.items")],
        ),
        (
            "switch",
            &[
                ("field", "state.score"),
                ("operator", "gt"),
                ("value", "0.5"),
                ("output_port", "sales"),
            ],
        ),
        ("loop", &[("mode", "array"), ("source", "state.items")]),
        ("merge", &[("strategy", "all")]),
        ("wait", &[("mode", "duration"), ("duration", "30")]),
        ("code", &[("language", "rust"), ("source", "fn main() {}")]),
        (
            "database",
            &[("provider", "postgres"), ("connection", "{{DATABASE_URL}}")],
        ),
        ("email", &[("mode", "send"), ("to", "a@b.c")]),
        (
            "notification",
            &[
                ("channel", "slack"),
                ("webhook_url", "https://hooks"),
                ("message", "hi"),
            ],
        ),
        ("rss", &[("feed_url", "https://feed.xml")]),
        ("file", &[("operation", "read"), ("path", "./in.csv")]),
    ];
    assert_eq!(cases.len(), 14, "all fourteen types are covered");
    for (action, pairs) in cases {
        validate(&node(action, pairs), action)
            .unwrap_or_else(|e| panic!("`{action}` must validate: {}", e.reason));
    }
}

#[test]
fn the_runtime_spelling_wins_over_the_old_panels() {
    // Four places the old UI offered a value the runtime does not accept.
    let doc = document(&node("trigger", &[("mode", "cron")]), "trigger").unwrap();
    assert_eq!(doc["triggerType"], "schedule", "cron is called schedule");

    let doc = document(&node("database", &[("provider", "postgres")]), "database").unwrap();
    assert_eq!(
        doc["connection"]["databaseType"], "postgresql",
        "not `postgres`"
    );

    let doc = document(&node("email", &[("mode", "read")]), "email").unwrap();
    assert_eq!(doc["mode"], "monitor", "reading is called monitor");

    let doc = document(&node("loop", &[("mode", "array")]), "loop").unwrap();
    assert_eq!(doc["loopType"], "for_each");
}

#[test]
fn a_language_the_runtime_cannot_run_is_refused_with_the_alternatives() {
    // The old Code panel offered Python; CodeLanguage has no such variant.
    let e = validate(
        &node("code", &[("language", "python"), ("source", "x=1")]),
        "code",
    )
    .expect_err("python is not a CodeLanguage");
    assert!(
        e.reason.contains("rust, javascript or typescript"),
        "{}",
        e.reason
    );
}

#[test]
fn file_move_is_refused_with_what_to_do_instead() {
    // The old File panel offered Move; FileOperation has read/write/delete/list.
    let e = validate(&node("file", &[("operation", "move")]), "file")
        .expect_err("move is not a FileOperation");
    assert!(e.reason.contains("read then a write"), "{}", e.reason);
}

#[test]
fn set_variables_come_from_key_value_lines() {
    let doc = document(
        &node("set", &[("values", "company=Acme\n\nscore=0.8")]),
        "set",
    )
    .unwrap();
    let vars = doc["variables"].as_array().unwrap();
    assert_eq!(vars.len(), 2, "blank lines are skipped: {vars:#?}");
    assert!(
        vars.iter()
            .any(|v| v["key"] == "company" && v["value"] == "Acme")
    );
}

#[test]
fn a_switch_carries_its_condition_and_output_port() {
    let doc = document(
        &node(
            "switch",
            &[
                ("field", "state.score"),
                ("operator", "gt"),
                ("value", "0.5"),
                ("output_port", "sales"),
            ],
        ),
        "switch",
    )
    .unwrap();
    let c = &doc["conditions"][0];
    assert_eq!(c["expression"]["field"], "state.score");
    assert_eq!(c["expression"]["operator"], "gt");
    assert_eq!(c["outputPort"], "sales");
}
