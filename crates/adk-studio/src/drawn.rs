//! Forms and cards an agent drew, and a person sending a form back.
//!
//! An agent given `adk-surface`'s render tools (the built-in toolset
//! `adk_surface_genui_forms`) answers with drawings: a draw tool's result
//! carries the whole surface under `drawn` (A2UI v0.9.1 messages and the
//! actions its buttons ask for). Studio shows the newest version of each
//! surface in the conversation.
//!
//! A form's button never runs anything by itself. It names one of the
//! drawing agent's own tools and how to fill its arguments (a constant or a
//! field's value). Sending the form checks the person's values against the
//! form as drawn, resolves the call, and starts the agent's next turn
//! carrying that call (adk-core's `RequestedCall`, the same thing
//! `adk-surface` delivers). The agent then runs it, or holds it for a
//! decision when it asks before using that tool, and answers.
//!
//! The checks mirror `adk-surface`'s own (`genui/submit.rs`, which is private
//! to that crate): the surface exists and the send is for its newest version,
//! the action is one the form declares, every value names a field and fits
//! its type, required fields are filled and emails look like emails, and a
//! version is sent once.

use adk_studio_core::TargetEvent;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use uuid::Uuid;

/// One version of one surface, as a draw tool's result recorded it.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub surface_id: String,
    pub version: u64,
    pub title: Option<String>,
    pub deleted: bool,
    pub components: Vec<Value>,
    pub data: Map<String, Value>,
    pub actions: Vec<Value>,
    /// The sequence of the event that drew it, which orders drawings and
    /// ties each to its place in the transcript.
    pub sequence: u64,
}

/// What a person sends: values by field name or data path (`amount` or
/// `/amount`), and the button they pressed.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct FormSend {
    pub surface_id: String,
    /// The version the person saw. Left out, the newest.
    #[serde(default)]
    pub version: Option<u64>,
    /// The button's action. Left out, the form's first.
    #[serde(default)]
    pub action_id: Option<String>,
    #[serde(default)]
    pub values: Map<String, Value>,
}

/// A send checked against the form and ready to start the turn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ResolvedSend {
    pub surface_id: String,
    pub version: u64,
    pub action_id: String,
    pub tool: String,
    pub args: Value,
    /// What the transcript shows for the person's turn.
    pub shown: String,
}

impl ResolvedSend {
    /// The `requested_call` the generated target turns into a `RequestedCall`.
    pub fn requested_call(&self) -> Value {
        json!({
            "tool": self.tool,
            "args": self.args,
            "surface_id": self.surface_id,
            "version": self.version,
            "action_id": self.action_id,
            "person": "local",
        })
    }
}

fn drawing_from(sequence: u64, drawn: &Value) -> Option<Drawing> {
    let surface_id = drawn["surfaceId"].as_str()?.to_owned();
    let mut components = Vec::new();
    let mut data = Map::new();
    for message in drawn["messages"].as_array().into_iter().flatten() {
        if let Some(list) = message["updateComponents"]["components"].as_array() {
            components = list.clone();
        }
        let update = &message["updateDataModel"];
        if update.is_object() {
            match (update["path"].as_str(), &update["value"]) {
                (None | Some("/"), Value::Object(model)) => data = model.clone(),
                (Some(path), value) if path.starts_with('/') && !value.is_null() => {
                    data.insert(path.trim_start_matches('/').to_owned(), value.clone());
                }
                _ => {}
            }
        }
    }
    Some(Drawing {
        surface_id,
        version: drawn["version"].as_u64().unwrap_or(0),
        title: drawn["title"].as_str().map(str::to_owned),
        deleted: drawn["deleted"].as_bool().unwrap_or(false),
        components,
        data,
        actions: drawn["actions"].as_array().cloned().unwrap_or_default(),
        sequence,
    })
}

/// Every drawing in a run's events, oldest first: the `drawn` record of each
/// draw tool's result.
pub fn drawings_in(events: &[TargetEvent]) -> Vec<Drawing> {
    events
        .iter()
        .filter_map(|event| {
            let wire = serde_json::to_value(event).ok()?;
            if wire["event"].as_str() != Some("tool_result") {
                return None;
            }
            let payload = &wire["payload"];
            let drawn = &payload["result"]["drawn"];
            drawn.is_object().then(|| drawing_from(event.sequence, drawn))?
        })
        .collect()
}

/// One input of a form, by data path.
struct Field {
    label: String,
    component: String,
    variant: String,
    checks: Vec<Value>,
}

fn fields(drawing: &Drawing) -> BTreeMap<String, Field> {
    let mut fields = BTreeMap::new();
    for component in &drawing.components {
        let kind = component["component"].as_str().unwrap_or_default();
        if !matches!(kind, "TextField" | "CheckBox" | "ChoicePicker" | "Slider" | "DateTimeInput") {
            continue;
        }
        let Some(path) = component["value"]["path"].as_str() else {
            continue;
        };
        fields.insert(
            path.to_owned(),
            Field {
                label: component["label"].as_str().unwrap_or(path).to_owned(),
                component: kind.to_owned(),
                variant: component["variant"].as_str().unwrap_or_default().to_owned(),
                checks: component["checks"].as_array().cloned().unwrap_or_default(),
            },
        );
    }
    fields
}

/// The value as the field's type wants it, or why it does not fit.
fn typed(field: &Field, value: &Value) -> Result<Value, String> {
    match (field.component.as_str(), field.variant.as_str(), value) {
        ("CheckBox", _, Value::Bool(_)) => Ok(value.clone()),
        ("CheckBox", _, Value::String(text)) if text == "true" || text == "false" => {
            Ok(Value::Bool(text == "true"))
        }
        ("CheckBox", _, _) => Err("expects yes or no".into()),
        ("TextField", "number", Value::Number(_)) | ("Slider", _, Value::Number(_)) => Ok(value.clone()),
        ("TextField", "number", Value::String(text)) | ("Slider", _, Value::String(text)) => {
            let text = text.trim();
            // A whole number stays whole: "40" is 40, not 40.0.
            text.parse::<i64>()
                .map(|whole| json!(whole))
                .or_else(|_| {
                    text.parse::<f64>()
                        .ok()
                        .and_then(serde_json::Number::from_f64)
                        .map(Value::Number)
                        .ok_or(())
                })
                .map_err(|()| "expects a number".to_string())
        }
        ("TextField" | "Slider", "number", _) => Err("expects a number".into()),
        ("ChoicePicker", _, Value::Array(items)) if items.iter().all(Value::is_string) => Ok(value.clone()),
        ("ChoicePicker", _, Value::String(choice)) => Ok(json!([choice])),
        ("ChoicePicker", _, _) => Err("expects one of its choices".into()),
        (_, _, Value::String(_)) => Ok(value.clone()),
        (_, _, Value::Number(number)) => Ok(Value::String(number.to_string())),
        _ => Err("expects text".into()),
    }
}

fn filled(value: Option<&Value>) -> bool {
    match value {
        // An unticked box is not filled in: a required one must be ticked.
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(text)) => !text.trim().is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(_) => true,
    }
}

fn looks_like_email(value: Option<&Value>) -> bool {
    value.and_then(Value::as_str).is_some_and(|text| {
        let text = text.trim();
        let (local, domain) = text.split_once('@').unwrap_or_default();
        !local.is_empty() && domain.contains('.') && !text.contains(char::is_whitespace)
    })
}

/// Check a send against the newest drawing of its surface and resolve the
/// call its button asks for.
pub fn resolve(drawings: &[Drawing], send: &FormSend) -> Result<ResolvedSend, String> {
    let latest = drawings
        .iter()
        .filter(|drawing| drawing.surface_id == send.surface_id)
        .max_by_key(|drawing| drawing.version)
        .ok_or_else(|| format!("this run drew no surface `{}`", send.surface_id))?;
    if latest.deleted || send.version.is_some_and(|version| version != latest.version) {
        return Err("the agent changed this form since you saw it; send the newest one".into());
    }
    let action = match &send.action_id {
        Some(id) => latest
            .actions
            .iter()
            .find(|action| action["id"].as_str() == Some(id.as_str()))
            .ok_or_else(|| format!("this form has no button `{id}`; send one of its own"))?,
        None => latest
            .actions
            .first()
            .ok_or("this drawing has no button to send; it only shows something")?,
    };
    let fields = fields(latest);
    let mut model = latest.data.clone();
    for (key, value) in &send.values {
        let path = if key.starts_with('/') { key.clone() } else { format!("/{key}") };
        let field = fields
            .get(&path)
            .ok_or_else(|| format!("this form has no field `{}`", path.trim_start_matches('/')))?;
        let value = typed(field, value).map_err(|why| format!("{}: {why}", field.label))?;
        model.insert(path.trim_start_matches('/').to_owned(), value);
    }
    for (path, field) in &fields {
        let value = model.get(path.trim_start_matches('/'));
        for check in &field.checks {
            let message = check["message"].as_str().unwrap_or("this is not right");
            let holds = match check["condition"]["call"].as_str() {
                Some("required") => filled(value),
                Some("email") => !filled(value) || looks_like_email(value),
                // A check this host does not know is left to the agent.
                _ => true,
            };
            if !holds {
                return Err(format!("{}: {message}", field.label));
            }
        }
    }
    let mut args = Map::new();
    for (name, arg) in action["args"].as_object().into_iter().flatten() {
        let resolved = match arg.as_object() {
            Some(object) if object.len() == 1 && object.get("path").is_some_and(Value::is_string) => {
                let path = object["path"].as_str().unwrap_or_default();
                model.get(path.trim_start_matches('/')).cloned().unwrap_or(Value::Null)
            }
            _ => arg.clone(),
        };
        args.insert(name.clone(), resolved);
    }
    let summary = fields
        .iter()
        .filter_map(|(path, field)| {
            let value = model.get(path.trim_start_matches('/'))?;
            filled(Some(value)).then(|| {
                let shown = match value {
                    Value::String(text) => text.clone(),
                    Value::Bool(true) => "yes".into(),
                    Value::Bool(false) => "no".into(),
                    Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "),
                    other => other.to_string(),
                };
                format!("{}: {shown}", field.label)
            })
        })
        .collect::<Vec<_>>()
        .join(" · ");
    let title = latest.title.clone().unwrap_or_else(|| latest.surface_id.clone());
    let label = action["label"].as_str().unwrap_or("Send");
    Ok(ResolvedSend {
        surface_id: latest.surface_id.clone(),
        version: latest.version,
        action_id: action["id"].as_str().unwrap_or_default().to_owned(),
        tool: action["tool"].as_str().unwrap_or_default().to_owned(),
        args: Value::Object(args),
        shown: if summary.is_empty() {
            format!("{label} · {title}")
        } else {
            format!("{label} · {title} — {summary}")
        },
    })
}

/// A drawing in plain text, for a terminal or a coding agent: its title, each
/// field with its type and current value, and its buttons.
pub fn describe(drawing: &Drawing) -> String {
    let mut out = format!("[{}] {}", if drawing.actions.is_empty() { "card" } else { "form" }, drawing.title.as_deref().unwrap_or(&drawing.surface_id));
    if drawing.deleted {
        out.push_str(" (removed)");
        return out;
    }
    for component in &drawing.components {
        let kind = component["component"].as_str().unwrap_or_default();
        match kind {
            "TextField" | "CheckBox" | "ChoicePicker" | "Slider" | "DateTimeInput" => {
                let path = component["value"]["path"].as_str().unwrap_or_default();
                let name = path.trim_start_matches('/');
                let mut kind = match (kind, component["variant"].as_str()) {
                    ("TextField", Some("number")) | ("Slider", _) => "number".to_string(),
                    ("CheckBox", _) => "yes/no".to_string(),
                    ("DateTimeInput", _) => "date".to_string(),
                    ("ChoicePicker", _) => {
                        let options = component["options"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|option| option["value"].as_str())
                            .collect::<Vec<_>>();
                        if options.is_empty() { "choice".to_string() } else { format!("one of {}", options.join(", ")) }
                    }
                    _ => "text".to_string(),
                };
                if component["checks"].as_array().is_some_and(|checks| {
                    checks.iter().any(|check| check["condition"]["call"] == "required")
                }) {
                    kind.push_str(", required");
                }
                let current = drawing.data.get(name).filter(|value| filled(Some(value)));
                out.push_str(&format!(
                    "\n  {} [{name}] ({kind}){}",
                    component["label"].as_str().unwrap_or(name),
                    current.map(|value| format!(" = {value}")).unwrap_or_default()
                ));
            }
            "Text" if component["id"] != "title" && !component["id"].as_str().unwrap_or_default().ends_with("-label") => {
                if let Some(text) = component["text"].as_str() {
                    out.push_str(&format!("\n  {text}"));
                }
            }
            _ => {}
        }
    }
    for action in &drawing.actions {
        out.push_str(&format!(
            "\n  <{}> asks to run {}",
            action["label"].as_str().unwrap_or("Send"),
            action["tool"].as_str().unwrap_or("a tool")
        ));
    }
    out
}

/// Field values typed in a terminal: `amount=40 reason="charged twice" copy=yes`.
/// A value in double quotes may hold spaces; `yes`/`no` become true/false.
pub fn parse_values(text: &str) -> Result<Map<String, Value>, String> {
    let mut values = Map::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        let (name, after) = rest
            .split_once('=')
            .ok_or_else(|| format!("`{rest}` is not field=value"))?;
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(format!("`{name}` is not a field name; write field=value"));
        }
        let (value, remaining) = if let Some(quoted) = after.strip_prefix('"') {
            let end = quoted.find('"').ok_or_else(|| format!("the value of `{name}` has no closing quote"))?;
            (quoted[..end].to_owned(), &quoted[end + 1..])
        } else {
            let end = after.find(char::is_whitespace).unwrap_or(after.len());
            (after[..end].to_owned(), &after[end..])
        };
        let value = match value.as_str() {
            "yes" | "true" => Value::Bool(true),
            "no" | "false" => Value::Bool(false),
            _ => Value::String(value),
        };
        values.insert(name.to_owned(), value);
        rest = remaining.trim_start();
    }
    Ok(values)
}

/// Versions of surfaces already sent, so a form is sent once.
fn sent() -> &'static Mutex<HashSet<(Uuid, String, u64)>> {
    static SENT: std::sync::OnceLock<Mutex<HashSet<(Uuid, String, u64)>>> = std::sync::OnceLock::new();
    SENT.get_or_init(Default::default)
}

/// Check and send a form a run's agent drew: the run's next turn carries the
/// call the form's button asks for.
pub async fn send_form(
    runs: &crate::local_run::LocalRunManager,
    workspace: crate::store::WorkspaceScope,
    run_id: Uuid,
    send: &FormSend,
) -> Result<(ResolvedSend, crate::local_run::LocalRunRecord), FormError> {
    let events = runs.events(workspace, run_id, 0).await.map_err(FormError::Run)?;
    let resolved = resolve(&drawings_in(&events), send).map_err(FormError::Invalid)?;
    let key = (run_id, resolved.surface_id.clone(), resolved.version);
    if !sent().lock().expect("sent forms lock").insert(key.clone()) {
        return Err(FormError::Invalid("this form was sent already; the agent can draw it again".into()));
    }
    let record = runs
        .input_with(workspace, run_id, String::new(), Some(resolved.requested_call()), Some(resolved.shown.clone()))
        .await;
    match record {
        Ok(record) => Ok((resolved, record)),
        Err(error) => {
            // Nothing was sent: the person can try again.
            sent().lock().expect("sent forms lock").remove(&key);
            Err(FormError::Run(error))
        }
    }
}

#[derive(Debug)]
pub enum FormError {
    /// The send does not fit the form; the message says why in the person's terms.
    Invalid(String),
    Run(crate::local_run::LocalRunError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use adk_studio_core::GENERATED_TARGET_PROTOCOL_VERSION;

    /// The envelope `render_form` returns for the refund form used across tests.
    fn refund_form(version: u64) -> Value {
        json!({
            "surfaceId": "form-refund", "version": version, "kind": "form",
            "catalogId": "https://adk-rust.com/a2ui/catalogs/forms/1.0/catalog.json",
            "title": "Refund request",
            "messages": [
                { "version": "v0.9.1", "createSurface": { "surfaceId": "form-refund", "catalogId": "forms" } },
                { "version": "v0.9.1", "updateComponents": { "surfaceId": "form-refund", "components": [
                    { "id": "root", "component": "Card", "child": "body" },
                    { "id": "field-amount", "component": "TextField", "label": "Amount", "value": { "path": "/amount" }, "variant": "number",
                      "checks": [{ "condition": { "call": "required", "args": { "value": { "path": "/amount" } } }, "message": "Fill this in" }] },
                    { "id": "field-email", "component": "TextField", "label": "Email", "value": { "path": "/email" }, "variant": "shortText",
                      "checks": [{ "condition": { "call": "email", "args": { "value": { "path": "/email" } } }, "message": "Enter an email address" }] },
                    { "id": "field-reason", "component": "ChoicePicker", "label": "Reason", "value": { "path": "/reason" }, "options": [] },
                    { "id": "field-copy", "component": "CheckBox", "label": "Send me a copy", "value": { "path": "/copy" } }
                ] } },
                { "version": "v0.9.1", "updateDataModel": { "surfaceId": "form-refund", "value": { "amount": "", "email": "", "reason": [], "copy": false } } }
            ],
            "actions": [
                { "id": "send", "label": "Ask for the refund", "tool": "issue_refund",
                  "args": { "amount": { "path": "/amount" }, "reason": { "path": "/reason" }, "order": "A-1" } }
            ]
        })
    }

    fn result(sequence: u64, drawn: Value) -> TargetEvent {
        serde_json::from_value(json!({
            "protocol_version": GENERATED_TARGET_PROTOCOL_VERSION,
            "request_id": null, "session_id": Uuid::nil(), "sequence": sequence,
            "event": "tool_result",
            "payload": { "name": "render_form", "call_id": format!("c{sequence}"), "result": { "drawn": drawn } }
        }))
        .unwrap()
    }

    fn send(values: Value) -> FormSend {
        FormSend {
            surface_id: "form-refund".into(),
            version: None,
            action_id: None,
            values: values.as_object().cloned().unwrap_or_default(),
        }
    }

    #[test]
    fn drawings_come_from_draw_results() {
        let text = serde_json::from_value::<TargetEvent>(json!({
            "protocol_version": GENERATED_TARGET_PROTOCOL_VERSION, "request_id": null,
            "session_id": Uuid::nil(), "sequence": 1, "event": "output_chunk", "payload": { "text": "hi" }
        }))
        .unwrap();
        let drawings = drawings_in(&[text, result(2, refund_form(1)), result(3, refund_form(2))]);
        assert_eq!(drawings.len(), 2);
        assert_eq!(drawings[1].version, 2);
        assert_eq!(drawings[1].sequence, 3);
        assert_eq!(drawings[0].components.len(), 5);
        assert_eq!(drawings[0].data["copy"], json!(false));
    }

    #[test]
    fn a_good_send_resolves_the_buttons_call() {
        let drawings = drawings_in(&[result(1, refund_form(1))]);
        let resolved = resolve(&drawings, &send(json!({ "amount": "40", "reason": "duplicate", "/copy": true }))).unwrap();
        assert_eq!(resolved.tool, "issue_refund");
        assert_eq!(resolved.action_id, "send");
        assert_eq!(resolved.version, 1);
        assert_eq!(resolved.args, json!({ "amount": 40, "reason": ["duplicate"], "order": "A-1" }));
        assert_eq!(
            resolved.shown,
            "Ask for the refund · Refund request — Amount: 40 · Send me a copy: yes · Reason: duplicate"
        );
        let call = resolved.requested_call();
        assert_eq!(call["surface_id"], "form-refund");
        assert_eq!(call["person"], "local");
    }

    #[test]
    fn a_bad_send_says_what_to_correct() {
        let drawings = drawings_in(&[result(1, refund_form(1)), result(2, refund_form(2))]);
        let fail = |send: FormSend| resolve(&drawings, &send).unwrap_err();
        assert_eq!(fail(send(json!({}))), "Amount: Fill this in");
        assert_eq!(fail(send(json!({ "amount": "forty" }))), "Amount: expects a number");
        assert_eq!(fail(send(json!({ "amount": 4, "email": "nope" }))), "Email: Enter an email address");
        assert_eq!(fail(send(json!({ "amount": 4, "shoe": 9 }))), "this form has no field `shoe`");
        assert_eq!(fail(send(json!({ "amount": 4, "copy": "maybe" }))), "Send me a copy: expects yes or no");
        let mut old = send(json!({ "amount": 4 }));
        old.version = Some(1);
        assert_eq!(fail(old), "the agent changed this form since you saw it; send the newest one");
        let mut other = send(json!({ "amount": 4 }));
        other.action_id = Some("delete".into());
        assert_eq!(fail(other), "this form has no button `delete`; send one of its own");
        let mut unknown = send(json!({}));
        unknown.surface_id = "nothing".into();
        assert_eq!(fail(unknown), "this run drew no surface `nothing`");
    }

    #[test]
    fn values_typed_in_a_terminal_are_read() {
        assert_eq!(
            Value::Object(parse_values(r#"amount=40 reason="charged twice" copy=yes"#).unwrap()),
            json!({ "amount": "40", "reason": "charged twice", "copy": true })
        );
        assert!(parse_values("").unwrap().is_empty());
        assert_eq!(parse_values("amount").unwrap_err(), "`amount` is not field=value");
        assert_eq!(parse_values(r#"note="open"#).unwrap_err(), "the value of `note` has no closing quote");
    }

    #[test]
    fn a_drawing_reads_as_text() {
        let drawing = &drawings_in(&[result(1, refund_form(1))])[0];
        assert_eq!(
            describe(drawing),
            "[form] Refund request\n  Amount [amount] (number, required)\n  Email [email] (text)\n  Reason [reason] (choice)\n  Send me a copy [copy] (yes/no)\n  <Ask for the refund> asks to run issue_refund"
        );
    }

    #[test]
    fn a_card_without_buttons_cannot_be_sent() {
        let mut card = refund_form(1);
        card["actions"] = json!([]);
        let error = resolve(&drawings_in(&[result(1, card)]), &send(json!({ "amount": 4 }))).unwrap_err();
        assert_eq!(error, "this drawing has no button to send; it only shows something");
    }
}
