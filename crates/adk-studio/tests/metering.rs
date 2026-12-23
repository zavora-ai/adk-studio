//! Metering. Requirement 8.1.

use adk_studio::metering::{estimate, price};
use adk_studio::schema::*;

/// Replace the default agent, so a project has exactly the agents a test means.
/// A new project arrives with one already wired in.
fn only(p: &mut ProjectSchema, nodes: Vec<NodeSchema>) {
    let wf = p.workflows.get_mut("main").expect("main");
    wf.nodes
        .retain(|n| !matches!(n.kind, NodeKind::Agent { .. }));
    wf.nodes.extend(nodes);
}

fn agent(id: &str, model: &str, instruction: &str, tools: usize) -> NodeSchema {
    NodeSchema {
        id: id.into(),
        label: id.into(),
        kind: NodeKind::Agent {
            model: model.into(),
            instruction: instruction.into(),
            tools: (0..tools)
                .map(|i| ToolRef {
                    key: format!("t{i}"),
                    name: format!("t{i}"),
                })
                .collect(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    }
}

#[test]
fn an_unpriced_model_yields_no_number_at_all() {
    // The inherited fallback invents $1/$3 per million here.
    assert!(price("some-new-model-nobody-listed").is_none());
    assert!(price("gemini-2.5-flash").is_some());
}

#[test]
fn the_models_studio_starts_people_on_are_priced() {
    for model in [
        "claude-opus-5-5",
        "claude-sonnet-5-5",
        "claude-haiku-5-5",
        "gemini-3.8-flash",
        Provider::OpenAi.default_model(),
    ] {
        let rate = price(model).unwrap_or_else(|| panic!("{model} has no rate"));
        assert!(rate.input > 0.0 && rate.output > rate.input, "{model}: {rate:?}");
    }
}

#[test]
fn local_inference_is_free_not_billed_at_a_fallback_rate() {
    let p = price("ollama/llama3").expect("local models are priced, at zero");
    assert_eq!(p.input, 0.0);
    assert_eq!(p.output, 0.0);
}

#[test]
fn input_is_derived_and_output_is_a_ceiling() {
    let mut p = ProjectSchema::new("bounded");
    // 40 chars ≈ 10 tokens, + 380 overhead + 2 tools × 120
    only(
        &mut p,
        vec![agent("a1", "gemini-2.5-flash", &"x".repeat(40), 2)],
    );

    let e = estimate(&p);
    assert_eq!(e.agents.len(), 1);
    assert_eq!(e.input, 10 + 380 + 240, "input is computed, not guessed");
    assert_eq!(e.output, 2048, "output is the max-token ceiling");
    assert!(e.cost.is_some());
    assert!(e.cost_label().starts_with("≤ $"), "{}", e.cost_label());
}

#[test]
fn one_unpriced_agent_withholds_the_whole_total() {
    let mut p = ProjectSchema::new("mixed");
    only(
        &mut p,
        vec![
            agent("known", "gemini-2.5-flash", "hi", 0),
            agent("unknown", "brand-new-model", "hi", 0),
        ],
    );

    let e = estimate(&p);
    // A total that omits the unpriced agent would read as complete.
    assert!(e.cost.is_none(), "a partial total is worse than none");
    assert_eq!(e.unpriced, vec!["brand-new-model"]);
    assert_eq!(e.cost_label(), "—");
}

#[test]
fn the_estimate_spans_every_reachable_workflow() {
    let mut p = ProjectSchema::new("team wide");
    only(&mut p, vec![agent("a", "gemini-2.5-flash", "hi", 0)]);
    let mut child = WorkflowSchema::with_entry("child");
    child
        .nodes
        .retain(|n| !matches!(n.kind, NodeKind::Agent { .. }));
    child.nodes.push(agent("b", "gemini-2.5-flash", "hi", 0));
    p.workflows.insert("child".into(), child);
    p.team.members.push(TeamMember {
        id: "m1".into(),
        label: "Child".into(),
        workflow: "child".into(),
        position: (0.0, 0.0),
    });

    assert_eq!(
        estimate(&p).agents.len(),
        2,
        "a team's cost is the whole team's cost"
    );
}

#[test]
fn remote_calls_are_excluded_and_named() {
    let mut p = ProjectSchema::new("remote");
    only(&mut p, vec![agent("a", "gemini-2.5-flash", "hi", 0)]);
    let wf = p.workflows.get_mut("main").unwrap();
    wf.nodes.push(NodeSchema {
        id: "r".into(),
        label: "Policy".into(),
        kind: NodeKind::Remote {
            agent: "policy-check".into(),
            environment: "prod".into(),
        },
        ports: Vec::new(),
        config: Default::default(),
        position: (0.0, 0.0),
    });

    let e = estimate(&p);
    // The callee owns its model and instruction, so this project cannot bound
    // it — but staying silent about that would be worse than excluding it.
    assert_eq!(e.agents.len(), 1);
    assert_eq!(e.remote_calls, vec!["policy-check"]);
}

#[test]
fn a_project_with_no_agents_costs_nothing_rather_than_erroring() {
    let mut p = ProjectSchema::new("empty");
    only(&mut p, vec![]);
    let e = estimate(&p);
    assert_eq!(e.input, 0);
    assert_eq!(e.cost, Some(0.0));
}

#[test]
fn a_new_project_is_already_bounded() {
    // The default arrives with an agent, so it has a real ceiling from the
    // first moment rather than reading as free.
    let e = estimate(&ProjectSchema::new("default"));
    assert_eq!(e.agents.len(), 1);
    assert!(e.output > 0, "the output ceiling is reported");
    assert!(e.cost.is_some(), "the default model is priced");
}
