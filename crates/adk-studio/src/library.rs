//! The agent library: ready-made agents, kept as data in `library/*.json` and
//! embedded in the binary.
//!
//! A template names its agents, how they run together (in sequence, at once,
//! in a loop or by route), what a conversation starts at, a few first messages
//! and scripted tests. This module checks a template, turns it into a project
//! (`build`) or adds its agents to a project someone already has (`add_to`).
//! Both go through the editing contract, so what comes out is a project like
//! any other: it opens on the canvas, saves to the file and runs.

use crate::canonical_templates::{
    DEFAULT_TEMPLATE_MAX_OUTPUT_TOKENS, DEFAULT_TEMPLATE_MODEL, DEFAULT_TEMPLATE_PROVIDER,
    bundle_from_authoring, stable_component_id, stable_template_id,
};
use adk_studio_core::{
    AuthoringAgent, AuthoringAgentKind, AuthoringLlmAgent, AuthoringManualEntrypoint,
    AuthoringManualMode, AuthoringRoute, AuthoringRunnableKind, AuthoringRunnableRef,
    AuthoringSharedStatePolicy, AuthoringTestCase, AuthoringTestSuite, AuthoringToolset,
    BindingKind, CanonicalAuthoringProject, ProjectTemplatePackage, StableKey,
    StudioProjectBundle, TemplateAvailability, TemplateBindingRequirement, TemplatePackageError,
    TemplateProvenance, TemplateRequirements, executable_checksum, template_content_checksum,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(rust_embed::RustEmbed)]
#[folder = "library"]
struct Files;

/// The library's categories, in gallery order: key and display name.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("marketing", "Marketing"),
    ("sales", "Sales"),
    ("support", "Customer support"),
    ("creative", "Visual and creative"),
    ("writing", "Writing and publishing"),
    ("research", "Research and analysis"),
    ("operations", "Business operations"),
    ("people", "People and HR"),
    ("engineering", "Engineering"),
    ("finance", "Finance and legal"),
    ("education", "Education"),
    ("personal", "Personal productivity"),
];

/// Models a template may name. Others are set on the canvas.
const MODELS: &[&str] = &["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Simple,
    Intermediate,
    Advanced,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Simple => "simple",
            Level::Intermediate => "intermediate",
            Level::Advanced => "advanced",
        }
    }
}

/// What an agent may be given without anything to install.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    /// The model provider's own web search.
    WebSearch,
    /// Cards and tables in the conversation (adk-surface's render tools).
    Draw,
    /// Charts, metrics, sparklines and progress as well as cards and tables
    /// (adk-ui's insight catalog on the same render tools).
    Charts,
}

impl Tool {
    fn adapter(self) -> &'static str {
        match self {
            Tool::WebSearch => adk_studio_core::WEB_SEARCH_ADAPTER,
            Tool::Draw => adk_studio_core::GENUI_FORMS_ADAPTER,
            Tool::Charts => adk_studio_core::INSIGHT_ADAPTER,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Tool::WebSearch => "web_search",
            Tool::Draw => "draw",
            Tool::Charts => "charts",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Tool::WebSearch => "Web search",
            Tool::Draw => "Draws forms and cards",
            Tool::Charts => "Draws charts and metrics",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryAgent {
    pub key: String,
    pub name: String,
    pub description: String,
    pub instruction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<Tool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowKind {
    Sequential,
    Parallel,
    Loop,
    Route,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryRoute {
    pub label: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryFlow {
    pub key: String,
    pub name: String,
    pub kind: FlowKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_iterations: Option<u32>,
    /// A route flow: how the model picks a route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<LibraryRoute>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryTest {
    pub name: String,
    pub say: String,
    pub reply: String,
    pub expect: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub summary: String,
    pub description: String,
    pub level: Level,
    #[serde(default)]
    pub tags: Vec<String>,
    pub agents: Vec<LibraryAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flows: Vec<LibraryFlow>,
    pub entry: String,
    pub starters: Vec<String>,
    pub tests: Vec<LibraryTest>,
}

impl LibraryTemplate {
    /// The gallery name of its category.
    pub fn category_name(&self) -> &'static str {
        CATEGORIES
            .iter()
            .find(|(key, _)| *key == self.category)
            .map_or("Other", |(_, name)| name)
    }

    /// The tools any of its agents use.
    pub fn tools(&self) -> BTreeSet<Tool> {
        self.agents.iter().flat_map(|agent| agent.tools.iter().copied()).collect()
    }

    /// How its agents run together, in a word, for the gallery.
    pub fn shape(&self) -> &'static str {
        if self.flows.is_empty() {
            return "agent";
        }
        if self.flows.iter().any(|flow| flow.kind == FlowKind::Route) {
            "team"
        } else {
            "workflow"
        }
    }
}

/// A template that cannot be used, and why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}: {message}")]
pub struct LibraryError {
    pub file: String,
    pub message: String,
}

/// Every template in the library, checked, in gallery order (by category,
/// then simple before advanced, then by name). Loaded once.
pub fn templates() -> Result<&'static [LibraryTemplate], LibraryError> {
    static LOADED: OnceLock<Result<Vec<LibraryTemplate>, LibraryError>> = OnceLock::new();
    LOADED
        .get_or_init(load)
        .as_ref()
        .map(Vec::as_slice)
        .map_err(Clone::clone)
}

/// One template by id.
pub fn find(id: &str) -> Result<Option<&'static LibraryTemplate>, LibraryError> {
    Ok(templates()?.iter().find(|template| template.id == id))
}

fn load() -> Result<Vec<LibraryTemplate>, LibraryError> {
    let mut templates = Vec::new();
    let mut ids = BTreeSet::new();
    for file in Files::iter().filter(|file| file.ends_with(".json")) {
        let fail = |message: String| LibraryError { file: file.to_string(), message };
        let data = Files::get(&file).ok_or_else(|| fail("could not be read".into()))?;
        let mut deserializer = serde_json::Deserializer::from_slice(&data.data);
        let template: LibraryTemplate = serde_path_to_error::deserialize(&mut deserializer)
            .map_err(|error| fail(format!("at `{}`: {}", error.path(), error.inner())))?;
        validate(&template).map_err(fail)?;
        if format!("{}.json", template.id) != *file {
            return Err(fail(format!("the file must be named `{}.json`", template.id)));
        }
        if !ids.insert(template.id.clone()) {
            return Err(fail(format!("the id `{}` is used twice", template.id)));
        }
        templates.push(template);
    }
    let order = |template: &LibraryTemplate| {
        CATEGORIES.iter().position(|(key, _)| *key == template.category).unwrap_or(usize::MAX)
    };
    templates.sort_by(|a, b| {
        order(a)
            .cmp(&order(b))
            .then(level_rank(a.level).cmp(&level_rank(b.level)))
            .then(a.name.cmp(&b.name))
    });
    Ok(templates)
}

fn level_rank(level: Level) -> u8 {
    match level {
        Level::Simple => 0,
        Level::Intermediate => 1,
        Level::Advanced => 2,
    }
}

fn is_kebab(value: &str) -> bool {
    !value.is_empty()
        && value.split('-').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit()))
}

fn is_snake(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().next().is_some_and(|byte| byte.is_ascii_lowercase())
        && value.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Every rule a template keeps. The message names the field.
pub fn validate(template: &LibraryTemplate) -> Result<(), String> {
    let LibraryTemplate { id, name, category, summary, description, tags, agents, flows, entry, starters, tests, .. } = template;
    if !is_kebab(id) {
        return Err(format!("`id` must be lowercase-kebab, not `{id}`"));
    }
    if !CATEGORIES.iter().any(|(key, _)| key == category) {
        return Err(format!("`category` `{category}` is not one of the library's categories"));
    }
    if !id.starts_with(&format!("{category}-")) {
        return Err(format!("`id` must start with its category, `{category}-`"));
    }
    // Adding the template to a project names its entrypoint after the id
    // (without the category), numbered when taken: that must be a valid key.
    let entry_key = format!("{}_99", id.split_once('-').map_or(id.as_str(), |(_, rest)| rest).replace('-', "_"));
    StableKey::new(entry_key.clone())
        .map_err(|_| format!("`id` makes the entrypoint key `{entry_key}` when added to a project; start the part after the category with a letter and keep it short"))?;
    let bounded = |field: &str, value: &str, max: usize| -> Result<(), String> {
        let length = value.trim().chars().count();
        if length == 0 || length > max {
            return Err(format!("`{field}` must be 1 to {max} characters (it is {length})"));
        }
        Ok(())
    };
    bounded("name", name, 40)?;
    bounded("summary", summary, 140)?;
    bounded("description", description, 600)?;
    if !(1..=5).contains(&tags.len()) || tags.iter().any(|tag| tag.trim().is_empty() || tag.to_lowercase() != *tag) {
        return Err("`tags` must be one to five lowercase words".into());
    }
    if agents.is_empty() {
        return Err("`agents` is empty".into());
    }
    let mut keys = BTreeSet::new();
    for (index, agent) in agents.iter().enumerate() {
        let at = |field: &str| format!("agents[{index}].{field}");
        if !is_snake(&agent.key) {
            return Err(format!("`{}` must be snake_case, not `{}`", at("key"), agent.key));
        }
        if !keys.insert(agent.key.as_str()) {
            return Err(format!("the key `{}` is used twice", agent.key));
        }
        bounded(&at("name"), &agent.name, 32)?;
        bounded(&at("description"), &agent.description, 120)?;
        let words = agent.instruction.split_whitespace().count();
        if !(60..=600).contains(&words) {
            return Err(format!("`{}` must be 60 to 600 words (it is {words})", at("instruction")));
        }
        if let Some(model) = &agent.model
            && !MODELS.contains(&model.as_str())
        {
            return Err(format!("`{}` `{model}` is not one of {}", at("model"), MODELS.join(", ")));
        }
        if agent.temperature.is_some() {
            return Err(format!(
                "`{}`: Claude 5 models choose their own sampling and refuse a temperature; leave it out",
                at("temperature")
            ));
        }
        if agent.tools.contains(&Tool::Draw) && agent.tools.contains(&Tool::Charts) {
            return Err(format!("`{}`: `charts` includes `draw`; give the agent one of them", at("tools")));
        }
        if agent.max_output_tokens.is_some_and(|value| !(256..=32_000).contains(&value)) {
            return Err(format!("`{}` must be between 256 and 32000", at("max_output_tokens")));
        }
    }
    for (index, flow) in flows.iter().enumerate() {
        let at = |field: &str| format!("flows[{index}].{field}");
        if !is_snake(&flow.key) {
            return Err(format!("`{}` must be snake_case, not `{}`", at("key"), flow.key));
        }
        if !keys.insert(flow.key.as_str()) {
            return Err(format!("the key `{}` is used twice", flow.key));
        }
        bounded(&at("name"), &flow.name, 40)?;
        match flow.kind {
            FlowKind::Sequential | FlowKind::Parallel | FlowKind::Loop => {
                if flow.steps.len() < 2 {
                    return Err(format!("`{}` needs at least two steps", at("steps")));
                }
                if !flow.routes.is_empty() || flow.default.is_some() || flow.instruction.is_some() {
                    return Err(format!("`{}` is not a route flow: routes, default and instruction do not apply", at("kind")));
                }
            }
            FlowKind::Route => {
                if !flow.steps.is_empty() {
                    return Err(format!("`{}`: a route flow has routes, not steps", at("steps")));
                }
                let instruction = flow.instruction.as_deref().unwrap_or_default();
                if instruction.split_whitespace().count() < 8 {
                    return Err(format!("`{}` must say how to choose a route", at("instruction")));
                }
                if flow.routes.is_empty() {
                    return Err(format!("`{}` is empty", at("routes")));
                }
                let mut labels = BTreeSet::new();
                for route in &flow.routes {
                    if !is_snake(&route.label) || !labels.insert(route.label.as_str()) {
                        return Err(format!("`{}`: each label is a distinct snake_case word, not `{}`", at("routes"), route.label));
                    }
                    if !instruction.contains(route.label.as_str()) {
                        return Err(format!("`{}` must name the route `{}`", at("instruction"), route.label));
                    }
                }
            }
        }
        if flow.kind == FlowKind::Loop && !flow.max_iterations.is_some_and(|value| (1..=5).contains(&value)) {
            return Err(format!("`{}` must be 1 to 5", at("max_iterations")));
        }
        if flow.kind != FlowKind::Loop && flow.max_iterations.is_some() {
            return Err(format!("`{}` applies to loops only", at("max_iterations")));
        }
        if let Some(model) = &flow.model {
            if flow.kind != FlowKind::Route {
                return Err(format!("`{}` applies to route flows only", at("model")));
            }
            if !MODELS.contains(&model.as_str()) {
                return Err(format!("`{}` `{model}` is not one of {}", at("model"), MODELS.join(", ")));
            }
        }
    }
    // References, reachability, and a tree: every key used once below the entry.
    if !keys.contains(entry.as_str()) {
        return Err(format!("`entry` names `{entry}`, which is not an agent or a flow"));
    }
    let mut used = BTreeMap::<&str, usize>::new();
    for flow in flows {
        let children = children(flow);
        for child in &children {
            if !keys.contains(child) {
                return Err(format!("the flow `{}` names `{child}`, which is not an agent or a flow", flow.key));
            }
            if *child == flow.key {
                return Err(format!("the flow `{}` contains itself", flow.key));
            }
            *used.entry(child).or_default() += 1;
        }
    }
    if let Some((key, _)) = used.iter().find(|(_, count)| **count > 1) {
        return Err(format!("`{key}` is used by more than one flow; each agent and flow appears once"));
    }
    if used.contains_key(entry.as_str()) {
        return Err(format!("the entry `{entry}` is inside a flow"));
    }
    let mut reached = BTreeSet::new();
    let mut stack = vec![entry.as_str()];
    while let Some(key) = stack.pop() {
        if !reached.insert(key) {
            return Err(format!("the flows loop back to `{key}`"));
        }
        if let Some(flow) = flows.iter().find(|flow| flow.key == key) {
            stack.extend(children(flow));
        }
    }
    if let Some(unreached) = keys.iter().find(|key| !reached.contains(*key)) {
        return Err(format!("`{unreached}` is not reached from the entry `{entry}`"));
    }
    if !(1..=5).contains(&starters.len()) || starters.iter().any(|starter| starter.trim().is_empty()) {
        return Err("`starters` must be one to five first messages".into());
    }
    if starters.iter().collect::<BTreeSet<_>>().len() != starters.len() {
        return Err("`starters` has the same message twice".into());
    }
    // Names are how traces and routes find an agent.
    let mut names = BTreeSet::new();
    for name in agents.iter().map(|agent| &agent.name).chain(flows.iter().map(|flow| &flow.name)) {
        if !names.insert(name.trim().to_lowercase()) {
            return Err(format!("the name `{name}` is used twice; agents and flows need their own names"));
        }
    }
    if !(1..=5).contains(&tests.len()) {
        return Err("`tests` must have one to five cases".into());
    }
    for (index, test) in tests.iter().enumerate() {
        if test.name.trim().is_empty()
            || test.say.trim().is_empty()
            || test.reply.trim().is_empty()
            || test.expect.is_empty()
            || test.expect.iter().any(|word| word.trim().is_empty())
        {
            return Err(format!("`tests[{index}]` needs a name, what to say, a reply and what to expect"));
        }
        let reply = test.reply.to_lowercase();
        if let Some(missing) = test.expect.iter().find(|word| !reply.contains(&word.to_lowercase())) {
            return Err(format!("`tests[{index}].reply` does not contain the expected `{missing}`"));
        }
    }
    Ok(())
}

fn children(flow: &LibraryFlow) -> Vec<&str> {
    let mut children: Vec<&str> = flow.steps.iter().map(String::as_str).collect();
    children.extend(flow.routes.iter().map(|route| route.to.as_str()));
    if let Some(default) = &flow.default {
        children.push(default.as_str());
    }
    children
}

/// Where each agent and flow sits on the canvas: flows to the left of what
/// they run, the steps of a flow stacked in order.
fn layout(template: &LibraryTemplate) -> BTreeMap<String, (f64, f64)> {
    const LEFT: f64 = 220.0;
    const COLUMN: f64 = 300.0;
    const ROW: f64 = 130.0;
    const TOP: f64 = 70.0;
    fn place<'a>(
        template: &'a LibraryTemplate,
        key: &'a str,
        depth: usize,
        row: &mut usize,
        out: &mut BTreeMap<String, (f64, f64)>,
    ) -> f64 {
        let x = LEFT + depth as f64 * COLUMN;
        let y = match template.flows.iter().find(|flow| flow.key == key) {
            Some(flow) => {
                let ys: Vec<f64> = children(flow)
                    .into_iter()
                    .map(|child| place(template, child, depth + 1, row, out))
                    .collect();
                ys.iter().sum::<f64>() / ys.len().max(1) as f64
            }
            None => {
                let y = TOP + *row as f64 * ROW;
                *row += 1;
                y
            }
        };
        out.insert(key.to_string(), (x, y));
        y
    }
    let mut out = BTreeMap::new();
    let mut row = 0;
    place(template, &template.entry, 0, &mut row, &mut out);
    out
}

/// The template as the editing contract's agents, toolsets, entrypoint and
/// tests, with ids from `id_of` and positions moved by `offset`.
struct Parts {
    agents: Vec<AuthoringAgent>,
    toolsets: Vec<AuthoringToolset>,
    entrypoint: AuthoringManualEntrypoint,
    tests: AuthoringTestSuite,
}

fn parts(
    template: &LibraryTemplate,
    id_of: &dyn Fn(&str) -> Uuid,
    offset: (f64, f64),
    existing_toolsets: &[AuthoringToolset],
    entrypoint_key: &str,
    entrypoint_name: &str,
) -> Parts {
    let positions = layout(template);
    let position = |key: &str| {
        let (x, y) = positions.get(key).copied().unwrap_or((LEFT_FALLBACK, 0.0));
        (x + offset.0, y + offset.1)
    };
    let reference = |key: &str| AuthoringRunnableRef { kind: AuthoringRunnableKind::Agent, component_id: id_of(key) };

    // One toolset per built-in tool, shared by the agents that use it; the
    // project's own is reused when it has one.
    let mut toolsets = Vec::new();
    let mut toolset_ids = BTreeMap::new();
    for tool in template.tools() {
        let id = match existing_toolsets.iter().find(|toolset| toolset.builtin.as_deref() == Some(tool.adapter())) {
            Some(toolset) => toolset.id,
            None => {
                let id = id_of(&format!("toolset:{}", tool.key()));
                toolsets.push(AuthoringToolset {
                    id,
                    key: tool.key().into(),
                    name: tool.name().into(),
                    command: String::new(),
                    arguments: vec![],
                    credentials: vec![],
                    url: None,
                    headers: vec![],
                    builtin: Some(tool.adapter().into()),
                });
                id
            }
        };
        toolset_ids.insert(tool, id);
    }

    let mut agents: Vec<AuthoringAgent> = template
        .agents
        .iter()
        .map(|agent| {
            let (x, y) = position(&agent.key);
            let mut authored: AuthoringAgent = AuthoringLlmAgent {
                id: id_of(&agent.key),
                name: agent.name.clone(),
                description: agent.description.clone(),
                provider: DEFAULT_TEMPLATE_PROVIDER.into(),
                model: agent.model.clone().unwrap_or_else(|| DEFAULT_TEMPLATE_MODEL.into()),
                instruction: agent.instruction.trim().into(),
                temperature: agent.temperature,
                max_output_tokens: Some(agent.max_output_tokens.unwrap_or(DEFAULT_TEMPLATE_MAX_OUTPUT_TOKENS)),
                x,
                y,
            }
            .into();
            authored.toolsets = agent.tools.iter().map(|tool| toolset_ids[tool]).collect();
            authored
        })
        .collect();
    for flow in &template.flows {
        let (x, y) = position(&flow.key);
        let kind = match flow.kind {
            FlowKind::Sequential => AuthoringAgentKind::Sequential,
            FlowKind::Parallel => AuthoringAgentKind::Parallel,
            FlowKind::Loop => AuthoringAgentKind::Loop,
            FlowKind::Route => AuthoringAgentKind::LlmConditional,
        };
        let route = flow.kind == FlowKind::Route;
        agents.push(AuthoringAgent {
            id: id_of(&flow.key),
            name: flow.name.clone(),
            description: String::new(),
            kind,
            provider: route.then(|| DEFAULT_TEMPLATE_PROVIDER.into()),
            model: route.then(|| flow.model.clone().unwrap_or_else(|| DEFAULT_TEMPLATE_MODEL.into())),
            instruction: flow.instruction.clone(),
            temperature: None,
            max_output_tokens: None,
            members: flow.steps.iter().map(|step| reference(step)).collect(),
            shared_state: (flow.kind == FlowKind::Parallel).then_some(AuthoringSharedStatePolicy::Merge),
            max_iterations: flow.max_iterations,
            condition: None,
            if_true: None,
            if_false: None,
            routes: flow
                .routes
                .iter()
                .map(|route| AuthoringRoute { label: route.label.clone(), runnable: reference(&route.to) })
                .collect(),
            default_route: flow.default.as_deref().map(reference),
            code_runtime: None,
            max_error_chars: None,
            toolsets: vec![],
            ask_before_tools: false,
            ask_toolsets: Vec::new(),
            x,
            y,
        });
    }

    let entrypoint_id = id_of("entrypoint");
    let entrypoint = AuthoringManualEntrypoint {
        id: entrypoint_id,
        activation_id: id_of("activation"),
        key: entrypoint_key.into(),
        name: entrypoint_name.into(),
        mode: AuthoringManualMode::Conversation,
        agent_id: Some(id_of(&template.entry)),
        workflow_id: None,
        team_id: None,
        starters: Some(template.starters.clone()),
    };
    let tests = AuthoringTestSuite {
        id: id_of("tests"),
        name: format!("{} examples", template.name),
        entrypoint_id,
        cases: template
            .tests
            .iter()
            .enumerate()
            .map(|(index, test)| AuthoringTestCase {
                id: id_of(&format!("test:{index}")),
                name: test.name.clone(),
                input: test.say.clone(),
                reply: Some(test.reply.clone()),
                contains: test.expect.clone(),
                excludes: Vec::new(),
                more_in_file: false,
            })
            .collect(),
    };
    Parts { agents, toolsets, entrypoint, tests }
}

const LEFT_FALLBACK: f64 = 220.0;

/// A new project from a template, named `name`.
pub fn build(template: &LibraryTemplate, project_id: Uuid, name: &str) -> Result<StudioProjectBundle, TemplatePackageError> {
    let scope = format!("{project_id}:{}", template.id);
    let id_of = |key: &str| stable_component_id(&scope, key);
    let Parts { agents, toolsets, entrypoint, tests } = parts(template, &id_of, (0.0, 0.0), &[], "chat", "Chat");
    let schema_version = CanonicalAuthoringProject::blank(project_id, name).project.schema_version.to_string();
    bundle_from_authoring(CanonicalAuthoringProject {
        schema_version,
        project_id,
        name: name.into(),
        description: template.summary.clone(),
        agents,
        entrypoints: vec![entrypoint],
        toolsets,
        workflows: Vec::new(),
        teams: Vec::new(),
        tests: Some(vec![tests]),
    })
}

/// What adding a template to a project put there.
#[derive(Debug, Clone, Serialize)]
pub struct Added {
    /// The agent (or flow) a conversation with the added agents starts at.
    pub entry_agent_id: Uuid,
    /// The entrypoint added to talk to them.
    pub entrypoint_id: Uuid,
    pub entrypoint_name: String,
    /// Agents that call a model; the flows that run them are not counted.
    pub agents: usize,
}

/// Add a template's agents to `project`, beside what it has, with an
/// entrypoint of their own (so they can be talked to and tested at once) and
/// the template's tests. Fresh ids; the project's built-in toolsets are reused.
pub fn add_to(template: &LibraryTemplate, project: &mut CanonicalAuthoringProject) -> Added {
    let fresh: BTreeMap<String, Uuid> = template
        .agents
        .iter()
        .map(|agent| agent.key.clone())
        .chain(template.flows.iter().map(|flow| flow.key.clone()))
        .chain(["entrypoint", "activation", "tests", "toolset:web_search", "toolset:draw", "toolset:charts"].map(String::from))
        .chain((0..template.tests.len()).map(|index| format!("test:{index}")))
        .map(|key| (key, Uuid::now_v7()))
        .collect();
    let id_of = |key: &str| fresh.get(key).copied().unwrap_or_else(Uuid::now_v7);
    // To the right of everything already on the canvas.
    let right = project.agents.iter().map(|agent| agent.x).fold(0.0_f64, f64::max);
    let offset = if project.agents.is_empty() { (0.0, 0.0) } else { (right + 140.0, 0.0) };
    let taken: BTreeSet<&str> = project.entrypoints.iter().map(|entrypoint| entrypoint.key.as_str()).collect();
    let base_key = template.id.split_once('-').map_or(template.id.as_str(), |(_, rest)| rest).replace('-', "_");
    let key = (1..)
        .map(|n| if n == 1 { base_key.clone() } else { format!("{base_key}_{n}") })
        .find(|candidate| !taken.contains(candidate.as_str()))
        .expect("a free entrypoint key");
    let Parts { mut agents, toolsets, mut entrypoint, tests } =
        parts(template, &id_of, offset, &project.toolsets, &key, &template.name);
    // Names are how traces and routes find an agent: one the project already
    // has gets a number.
    let mut names: BTreeSet<String> = project.agents.iter().map(|agent| agent.name.clone()).collect();
    for agent in &mut agents {
        agent.name = unique_name(&agent.name, &mut names);
    }
    let mut entrypoint_names: BTreeSet<String> = project.entrypoints.iter().map(|entrypoint| entrypoint.name.clone()).collect();
    entrypoint.name = unique_name(&entrypoint.name, &mut entrypoint_names);
    let added = Added {
        entry_agent_id: id_of(&template.entry),
        entrypoint_id: entrypoint.id,
        entrypoint_name: entrypoint.name.clone(),
        agents: template.agents.len(),
    };
    project.agents.extend(agents);
    project.toolsets.extend(toolsets);
    project.entrypoints.push(entrypoint);
    project.tests.get_or_insert_with(Vec::new).push(tests);
    added
}

/// `name`, or `name 2`, `name 3`… when it is taken. Records the one chosen.
fn unique_name(name: &str, taken: &mut BTreeSet<String>) -> String {
    let chosen = (1..)
        .map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") })
        .find(|candidate| !taken.contains(candidate))
        .expect("a free name");
    taken.insert(chosen.clone());
    chosen
}

/// The library as template packages, for the template API every surface
/// already uses to start a project.
pub fn packages() -> Result<Vec<ProjectTemplatePackage>, TemplatePackageError> {
    let templates = templates().map_err(|error| TemplatePackageError::InvalidContent(error.to_string()))?;
    templates.iter().map(package).collect()
}

fn package(template: &LibraryTemplate) -> Result<ProjectTemplatePackage, TemplatePackageError> {
    let project_id = stable_component_id(&template.id, "project");
    let content = build(template, project_id, &template.name)?;
    let source_checksum = executable_checksum(&content.project)
        .map_err(|error| TemplatePackageError::Serialization(error.to_string()))?;
    let content_checksum = template_content_checksum(&content)?;
    let mut tags: BTreeSet<String> = template.tags.iter().cloned().collect();
    tags.extend([
        format!("level:{}", template.level.as_str()),
        format!("agents:{}", template.agents.len()),
        format!("category:{}", template.category),
        format!("library:{}", template.id),
        format!("provider:{DEFAULT_TEMPLATE_PROVIDER}"),
        "status:runnable".into(),
    ]);
    tags.extend(template.tools().into_iter().map(|tool| format!("uses:{}", tool.key())));
    let package = ProjectTemplatePackage {
        format_version: semver::Version::new(1, 0, 0),
        id: stable_template_id(&template.id),
        version: semver::Version::new(1, 0, 0),
        name: template.name.clone(),
        description: template.summary.clone(),
        vertical: template.category_name().into(),
        category: template.level.as_str().into(),
        tags,
        provenance: TemplateProvenance {
            publisher: "zavora".into(),
            source_project_id: Some(project_id),
            source_project_revision: Some(1),
            source_checksum: Some(source_checksum),
            created_at: "2026-11-21T00:00:00Z".into(),
        },
        requirements: TemplateRequirements {
            capabilities: BTreeSet::new(),
            minimum_plan: Some(StableKey::new("free").expect("static key")),
            bindings: vec![TemplateBindingRequirement {
                kind: BindingKind::Credential,
                key: StableKey::new("anthropic_api_key").expect("static key"),
                required: true,
            }],
        },
        availability: TemplateAvailability::Available,
        content: Some(content),
        content_checksum: Some(content_checksum),
        migration: None,
    };
    package.verify()?;
    Ok(package)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_template_loads_and_checks_clean() {
        let templates = templates().unwrap_or_else(|error| panic!("{error}"));
        assert!(!templates.is_empty());
        for template in templates {
            let bundle = build(template, Uuid::now_v7(), &template.name).unwrap_or_else(|error| panic!("{}: {error}", template.id));
            let findings: Vec<_> = crate::findings::check_bundle(&bundle)
                .iter()
                .map(|finding| format!("{} {}: {}", finding.code, finding.path, finding.message))
                .collect();
            assert!(findings.is_empty(), "{} has findings:\n{}", template.id, findings.join("\n"));
        }
    }

    #[test]
    fn every_template_can_be_added_to_a_project_that_has_agents() {
        let templates = templates().unwrap();
        // A project already built from a template: the one most like it, so
        // names and built-in tools clash on purpose.
        for template in templates {
            let base = &templates[(templates.iter().position(|other| other.id == template.id).unwrap() + 1) % templates.len()];
            let mut project = CanonicalAuthoringProject::from_bundle(&build(base, Uuid::now_v7(), "Base").unwrap()).unwrap();
            add_to(template, &mut project);
            add_to(template, &mut project);
            let mut bundle = CanonicalAuthoringProject::blank(project.project_id, &project.name);
            project.apply_to(&mut bundle).unwrap_or_else(|error| panic!("{}: {error}", template.id));
            let findings: Vec<_> = crate::findings::check_bundle(&bundle)
                .iter()
                .map(|finding| format!("{} {}: {}", finding.code, finding.path, finding.message))
                .collect();
            assert!(findings.is_empty(), "{} added twice to {} has findings:\n{}", template.id, base.id, findings.join("\n"));
        }
    }

    #[test]
    fn every_template_is_a_package_the_template_api_can_clone() {
        for package in packages().unwrap() {
            let bundle = package.instantiate(Uuid::now_v7(), "Copy").unwrap_or_else(|error| panic!("{}: {error}", package.name));
            assert_eq!(bundle.project.name, "Copy");
        }
    }

    fn sample() -> LibraryTemplate {
        let instruction = "word ".repeat(80);
        serde_json::from_value(serde_json::json!({
            "id": "support-sample",
            "name": "Sample desk",
            "category": "support",
            "summary": "A sample.",
            "description": "A sample desk for tests.",
            "level": "advanced",
            "tags": ["sample"],
            "agents": [
                { "key": "billing", "name": "Billing", "description": "Bills.", "instruction": instruction, "tools": ["web_search"] },
                { "key": "general", "name": "General", "description": "Everything else.", "instruction": instruction }
            ],
            "flows": [
                { "key": "desk", "name": "Desk", "kind": "route",
                  "instruction": "Choose billing for money questions, otherwise anything else goes to the default.",
                  "routes": [{ "label": "billing", "to": "billing" }], "default": "general", "model": "claude-haiku-5-5" }
            ],
            "entry": "desk",
            "starters": ["I was charged twice."],
            "tests": [{ "name": "Routes", "say": "Refund me", "reply": "Billing will help.", "expect": ["billing"] }]
        }))
        .unwrap()
    }

    #[test]
    fn a_template_builds_into_a_routed_team_with_its_tests() {
        let template = sample();
        validate(&template).unwrap();
        let bundle = build(&template, Uuid::now_v7(), "Desk").unwrap();
        assert_eq!(bundle.project.agents.len(), 3);
        assert_eq!(bundle.project.toolsets.len(), 1);
        assert_eq!(bundle.project.evaluation_suites.len(), 1);
        assert_eq!(bundle.project.evaluation_suites[0].cases.len(), 1);
        assert_eq!(crate::findings::check_bundle(&bundle), Vec::new());
    }

    #[test]
    fn adding_a_template_keeps_what_the_project_has() {
        let template = sample();
        let mut project = CanonicalAuthoringProject::from_bundle(&build(&template, Uuid::now_v7(), "Desk").unwrap()).unwrap();
        let before = project.agents.len();
        let first = add_to(&template, &mut project);
        let second = add_to(&template, &mut project);
        assert_eq!(project.agents.len(), before + 6);
        assert_eq!(first.agents, 2);
        // The project's web search toolset is shared, not copied.
        assert_eq!(project.toolsets.len(), 1);
        assert_eq!(project.entrypoints.len(), 3);
        assert_ne!(first.entrypoint_id, second.entrypoint_id);
        let keys: Vec<&str> = project.entrypoints.iter().map(|entrypoint| entrypoint.key.as_str()).collect();
        assert_eq!(keys, ["chat", "sample", "sample_2"]);
        let names: Vec<&str> = project.agents.iter().map(|agent| agent.name.as_str()).filter(|name| name.starts_with("Billing")).collect();
        assert_eq!(names, ["Billing", "Billing 2", "Billing 3"]);
        // Placed to the right of what was there.
        let added = project.agents.iter().find(|agent| agent.id == first.entry_agent_id).unwrap();
        assert!(added.x > 400.0);
        let mut bundle = CanonicalAuthoringProject::blank(project.project_id, &project.name);
        project.apply_to(&mut bundle).unwrap();
        assert_eq!(crate::findings::check_bundle(&bundle), Vec::new());
    }

    #[test]
    fn starters_and_limits_survive_an_editor_save() {
        let template = sample();
        let mut bundle = build(&template, Uuid::now_v7(), "Desk").unwrap();
        let entrypoint = bundle.project.entrypoints.values_mut().next().unwrap();
        assert_eq!(entrypoint.starters, vec!["I was charged twice.".to_string()]);
        assert_eq!(entrypoint.invocation.turn_timeout.millis, adk_studio_core::DEFAULT_TURN_TIMEOUT_MS);
        // A project that asks for a longer deadline still opens in the editor…
        entrypoint.invocation.turn_timeout.millis = 1_200_000;
        let mut authoring = CanonicalAuthoringProject::from_bundle(&bundle).unwrap();
        assert_eq!(authoring.entrypoints[0].starters.as_deref(), Some(&["I was charged twice.".to_string()][..]));
        // …and a save that does not send the starters keeps them and the deadline.
        authoring.entrypoints[0].starters = None;
        authoring.entrypoints[0].name = "Front desk".into();
        authoring.apply_to(&mut bundle).unwrap();
        let entrypoint = bundle.project.entrypoints.values().next().unwrap();
        assert_eq!(entrypoint.name, "Front desk");
        assert_eq!(entrypoint.invocation.turn_timeout.millis, 1_200_000);
        assert_eq!(entrypoint.starters, vec!["I was charged twice.".to_string()]);
        // Sending an empty list clears them.
        authoring.entrypoints[0].starters = Some(Vec::new());
        authoring.apply_to(&mut bundle).unwrap();
        assert!(bundle.project.entrypoints.values().next().unwrap().starters.is_empty());
    }

    #[test]
    fn the_rules_name_what_is_wrong() {
        let mut template = sample();
        template.flows[0].instruction = Some("Choose the right desk for this customer message please.".into());
        assert!(validate(&template).unwrap_err().contains("must name the route `billing`"));
        let mut template = sample();
        template.agents[1].key = "orphan".into();
        assert!(validate(&template).unwrap_err().contains("names `general`"));
        let mut template = sample();
        template.tests[0].expect = vec!["refund".into()];
        assert!(validate(&template).unwrap_err().contains("does not contain the expected `refund`"));
        let mut template = sample();
        template.agents[0].instruction = "Too short.".into();
        assert!(validate(&template).unwrap_err().contains("60 to 600 words"));
    }
}
