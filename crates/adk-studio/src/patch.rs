//! Small edits to a project document, addressed by path.
//!
//! Rewriting a whole project to change one field is slow for an agent, costs
//! it the full document in tokens each time, and gives it every chance to get
//! an unrelated part wrong. An edit names the place and the new value; the
//! rest of the document is never retyped.
//!
//! A path is a JSON Pointer (`/agents/<id>/name`). Three operations cover
//! authoring: `set` puts a value at a path (creating or replacing it),
//! `append` adds to the list at a path, `remove` deletes what is there. The
//! JSON Patch names `add` and `replace` are accepted as `set`, because that is
//! what an agent that knows JSON Patch will reach for.

use serde::Deserialize;
use serde_json::Value;

/// One edit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    #[serde(alias = "add", alias = "replace")]
    Set {
        path: String,
        value: Value,
    },
    Append {
        path: String,
        value: Value,
    },
    Remove {
        path: String,
    },
}

impl Edit {
    pub fn path(&self) -> &str {
        match self {
            Edit::Set { path, .. } | Edit::Append { path, .. } | Edit::Remove { path } => path,
        }
    }
}

/// Why an edit could not be applied. `index` is the edit's position in the
/// list, so the caller can say which one to correct.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError {
    pub index: usize,
    pub path: String,
    pub reason: String,
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "edit {} at `{}`: {}",
            self.index + 1,
            self.path,
            self.reason
        )
    }
}

impl std::error::Error for EditError {}

fn tokens(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = path.strip_prefix('/') else {
        return Err("a path starts with `/`, for example `/agents/<id>/name`".into());
    };
    Ok(rest
        .split('/')
        .map(|token| token.replace("~1", "/").replace("~0", "~"))
        .collect())
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
    }
}

/// Walk to the value at `tokens`, naming the first step that does not exist.
fn locate<'a>(root: &'a mut Value, tokens: &[String]) -> Result<&'a mut Value, String> {
    let mut current = root;
    for (depth, token) in tokens.iter().enumerate() {
        let here = format!("/{}", tokens[..depth].join("/"));
        current = match current {
            Value::Object(map) => {
                if !map.contains_key(token) {
                    let mut keys = map.keys().take(12).cloned().collect::<Vec<_>>().join(", ");
                    if map.len() > 12 {
                        keys.push_str(", ...");
                    }
                    return Err(format!(
                        "nothing named `{token}` under `{here}` (it has: {keys})"
                    ));
                }
                map.get_mut(token).expect("checked above")
            }
            Value::Array(items) => {
                let len = items.len();
                let index = token
                    .parse::<usize>()
                    .ok()
                    .filter(|index| *index < len)
                    .ok_or_else(|| {
                        format!("`{here}` is a list of {len}; `{token}` is not a position in it")
                    })?;
                &mut items[index]
            }
            other => {
                return Err(format!(
                    "`{here}` is {}, so it has nothing named `{token}`",
                    kind(other)
                ));
            }
        };
    }
    Ok(current)
}

fn apply_one(document: &mut Value, edit: &Edit) -> Result<(), String> {
    let tokens = tokens(edit.path())?;
    match edit {
        Edit::Append { value, .. } => match locate(document, &tokens)? {
            Value::Array(items) => {
                items.push(value.clone());
                Ok(())
            }
            other => Err(format!("append needs a list, and this is {}", kind(other))),
        },
        Edit::Set { value, .. } => {
            let Some((last, parents)) = tokens.split_last() else {
                return Err(
                    "the whole document cannot be replaced by an edit; write the project instead"
                        .into(),
                );
            };
            match locate(document, parents)? {
                Value::Object(map) => {
                    map.insert(last.clone(), value.clone());
                    Ok(())
                }
                Value::Array(items) => {
                    if last == "-" {
                        items.push(value.clone());
                        return Ok(());
                    }
                    let len = items.len();
                    match last.parse::<usize>() {
                        Ok(index) if index < len => {
                            items[index] = value.clone();
                            Ok(())
                        }
                        Ok(index) if index == len => {
                            items.push(value.clone());
                            Ok(())
                        }
                        _ => Err(format!(
                            "the list has {len} item(s); `{last}` is not a position in it"
                        )),
                    }
                }
                other => Err(format!("cannot set a field on {}", kind(other))),
            }
        }
        Edit::Remove { .. } => {
            let Some((last, parents)) = tokens.split_last() else {
                return Err("the whole document cannot be removed".into());
            };
            match locate(document, parents)? {
                Value::Object(map) => map
                    .remove(last)
                    .map(|_| ())
                    .ok_or_else(|| format!("nothing named `{last}` to remove")),
                Value::Array(items) => {
                    let len = items.len();
                    match last.parse::<usize>() {
                        Ok(index) if index < len => {
                            items.remove(index);
                            Ok(())
                        }
                        _ => Err(format!(
                            "the list has {len} item(s); `{last}` is not a position in it"
                        )),
                    }
                }
                other => Err(format!("cannot remove a field from {}", kind(other))),
            }
        }
    }
}

/// Apply every edit in order, or none of them: on an error the document is
/// left exactly as it was.
pub fn apply(document: &mut Value, edits: &[Edit]) -> Result<(), EditError> {
    let mut working = document.clone();
    for (index, edit) in edits.iter().enumerate() {
        apply_one(&mut working, edit).map_err(|reason| EditError {
            index,
            path: edit.path().to_string(),
            reason,
        })?;
    }
    *document = working;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn edits(value: Value) -> Vec<Edit> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn set_append_and_remove_reach_into_the_document() {
        let mut doc = json!({ "name": "Desk", "agents": { "a1": { "name": "Old", "tools": [] } }, "suites": [] });
        apply(
            &mut doc,
            &edits(json!([
                { "op": "set", "path": "/agents/a1/name", "value": "New" },
                { "op": "set", "path": "/agents/a2", "value": { "name": "Second" } },
                { "op": "append", "path": "/suites", "value": { "id": 1 } },
                { "op": "add", "path": "/suites/-", "value": { "id": 2 } },
                { "op": "replace", "path": "/suites/0/id", "value": 10 },
                { "op": "remove", "path": "/agents/a1/tools" },
            ])),
        )
        .unwrap();
        assert_eq!(
            doc,
            json!({
                "name": "Desk",
                "agents": { "a1": { "name": "New" }, "a2": { "name": "Second" } },
                "suites": [{ "id": 10 }, { "id": 2 }]
            })
        );
    }

    #[test]
    fn a_failed_edit_changes_nothing_and_says_which_and_why() {
        let original = json!({ "agents": { "a1": { "name": "Old" } }, "suites": [] });
        let mut doc = original.clone();
        let error = apply(
            &mut doc,
            &edits(json!([
                { "op": "set", "path": "/agents/a1/name", "value": "New" },
                { "op": "set", "path": "/agents/missing/name", "value": "x" },
            ])),
        )
        .unwrap_err();
        assert_eq!(doc, original, "the first edit was not kept");
        assert_eq!(error.index, 1);
        assert_eq!(
            error.to_string(),
            "edit 2 at `/agents/missing/name`: nothing named `missing` under `/agents` (it has: a1)"
        );
    }

    #[test]
    fn errors_explain_the_shape_they_met() {
        let mut doc = json!({ "name": "Desk", "suites": [1] });
        let fail =
            |doc: &mut Value, edit: Value| apply(doc, &edits(json!([edit]))).unwrap_err().reason;
        assert_eq!(
            fail(&mut doc, json!({ "op": "set", "path": "name", "value": 1 })),
            "a path starts with `/`, for example `/agents/<id>/name`"
        );
        assert_eq!(
            fail(
                &mut doc,
                json!({ "op": "append", "path": "/name", "value": 1 })
            ),
            "append needs a list, and this is a string"
        );
        assert_eq!(
            fail(
                &mut doc,
                json!({ "op": "set", "path": "/name/first", "value": 1 })
            ),
            "cannot set a field on a string"
        );
        assert_eq!(
            fail(&mut doc, json!({ "op": "remove", "path": "/suites/4" })),
            "the list has 1 item(s); `4` is not a position in it"
        );
        assert_eq!(
            fail(
                &mut doc,
                json!({ "op": "set", "path": "/suites/x/id", "value": 1 })
            ),
            "`/suites` is a list of 1; `x` is not a position in it"
        );
        assert!(
            fail(&mut doc, json!({ "op": "set", "path": "", "value": {} }))
                .contains("write the project instead")
        );
    }

    #[test]
    fn escaped_path_segments_are_decoded() {
        let mut doc = json!({ "a/b": { "c~d": 1 } });
        apply(
            &mut doc,
            &edits(json!([{ "op": "set", "path": "/a~1b/c~0d", "value": 2 }])),
        )
        .unwrap();
        assert_eq!(doc, json!({ "a/b": { "c~d": 2 } }));
    }
}
