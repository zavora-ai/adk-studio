//! Verification. Requirements 6.1–6.5.

use adk_studio::eval::*;
use adk_studio::schema::*;

/// A project whose single agent carries the given tools. A new project already
/// has an agent, so this configures it rather than adding a second.
fn project_with(tools: Vec<&str>, cases: Vec<CaseSchema>) -> ProjectSchema {
    let mut p = ProjectSchema::new("verified");
    let node = p
        .workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .expect("an agent");
    node.kind = NodeKind::Agent {
        model: "gemini-2.5-flash".into(),
        instruction: "Classify.".into(),
        tools: tools
            .into_iter()
            .map(|t| ToolRef {
                key: t.into(),
                name: t.into(),
            })
            .collect(),
    };
    p.cases = cases;
    p
}

fn case(id: &str, reply: &str, calls: Vec<&str>, want: &str, want_calls: Vec<&str>) -> CaseSchema {
    CaseSchema {
        id: id.into(),
        description: String::new(),
        input: "in".into(),
        scripted_response: reply.into(),
        scripted_calls: calls.into_iter().map(String::from).collect(),
        expect_text: want.into(),
        expect_calls: want_calls.into_iter().map(String::from).collect(),
        criteria: Criteria::default(),
        tags: Vec::new(),
    }
}

/// The tokenizer bug that made two cases fail on punctuation: a dot belongs to
/// `acme.com` but not to a sentence-final `archiving.`
#[test]
fn a_trailing_full_stop_does_not_change_a_word() {
    assert_eq!(
        similarity(
            "Insufficient information. Archiving.",
            "insufficient information archiving"
        ),
        1.0
    );
    // and a domain survives intact
    assert_eq!(similarity("Domain acme.com found", "acme.com"), 1.0);
    assert!(similarity("nothing alike", "completely different words") < 0.5);
}

#[test]
fn trajectory_compares_calls_not_capability() {
    // Expecting nothing called, on an agent that merely *has* a tool attached,
    // must pass: capability is a separate question.
    assert_eq!(trajectory(&[], &[]), 1.0);
    assert_eq!(
        trajectory(&["url".into()], &[]),
        0.0,
        "called something unexpected"
    );
    assert_eq!(trajectory(&["url".into()], &["url".into()]), 1.0);
    // order matters
    assert_eq!(
        trajectory(&["b".into(), "a".into()], &["a".into(), "b".into()]),
        0.0
    );
}

#[test]
fn a_case_expecting_no_tools_passes_on_an_agent_that_has_one() {
    let p = project_with(
        vec!["url_context"],
        vec![case("quiet", "Archiving.", vec![], "archiving", vec![])],
    );
    let out = score_all(&p);
    assert!(out[0].passed, "{:#?}", out);
    assert!(!out[0].unrunnable());
}

#[test]
fn an_expectation_naming_an_unreachable_tool_is_unrunnable_not_failed() {
    let p = project_with(
        vec![], // the agent has no tools
        vec![case(
            "needs_tool",
            "Looked it up.",
            vec!["url_context"],
            "looked",
            vec!["url_context"],
        )],
    );
    let out = score_all(&p);
    assert!(
        out[0].unrunnable(),
        "a case that cannot be judged is not a failing case"
    );
    assert_eq!(out[0].unreachable_tools, vec!["url_context"]);
    assert!(!out[0].passed);
}

#[test]
fn a_baseline_turns_pass_fail_into_better_worse() {
    let p = project_with(
        vec!["url_context"],
        vec![case(
            "c1",
            "Found acme.com",
            vec!["url_context"],
            "found acme.com",
            vec!["url_context"],
        )],
    );
    let first = score_all(&p);
    assert!(first[0].passed);

    let base = Baseline::from(&first);
    let v = compare(&first, Some(&base));
    assert!(v.regressions.is_empty());
    assert_eq!(v.summary(), "1 of 1 passing; no regressions");

    // Now weaken the reply and re-score.
    let mut worse = p.clone();
    worse.cases[0].scripted_response = "Found nothing".into();
    let second = score_all(&worse);
    let v2 = compare(&second, Some(&base));
    assert_eq!(v2.regressions.len(), 1, "{:#?}", v2);
    assert_eq!(v2.regressions[0].metric_name, "response_similarity");
    assert!(v2.regressions[0].delta > 0.0);
}

/// The honesty case: a score that did not move because nothing scored it must
/// never be summarised as "no regressions".
#[test]
fn a_case_that_stops_being_judgeable_is_not_reported_as_no_regressions() {
    let p = project_with(
        vec!["url_context"],
        vec![case(
            "c1",
            "Found it",
            vec!["url_context"],
            "found",
            vec!["url_context"],
        )],
    );
    let first = score_all(&p);
    let base = Baseline::from(&first);

    // Remove the tool: the case becomes unjudgeable, but its metrics are
    // unchanged, so a naive comparison would report no regression.
    let mut stripped = p.clone();
    let node = stripped
        .workflows
        .get_mut("main")
        .unwrap()
        .nodes
        .iter_mut()
        .find(|n| matches!(n.kind, NodeKind::Agent { .. }))
        .expect("an agent");
    if let NodeKind::Agent { tools, .. } = &mut node.kind {
        tools.clear();
    }
    let second = score_all(&stripped);
    let v = compare(&second, Some(&base));

    assert!(
        v.regressions.is_empty(),
        "the numbers genuinely did not move"
    );
    assert_eq!(v.unrunnable, vec!["c1"]);
    assert!(
        v.summary().contains("stopped being judgeable"),
        "must not claim all is well: {}",
        v.summary()
    );
}

#[test]
fn judge_based_criteria_are_absent_rather_than_invented() {
    // adk-eval carries four thresholds; only two can be scored without a model,
    // so the other two stay None until one is available.
    let c = Criteria::default();
    assert!(c.semantic_match.is_none());
    assert!(c.rubric_quality.is_none());
    assert_eq!(c.tool_trajectory, 1.0);
}

#[test]
fn the_junit_report_distinguishes_failure_from_unrunnable() {
    let p = project_with(
        vec![],
        vec![
            case("ok", "Archiving.", vec![], "archiving", vec![]),
            case("blocked", "x", vec![], "x", vec!["missing_tool"]),
        ],
    );
    let xml = junit(&score_all(&p));
    assert!(xml.contains("tests=\"2\""), "{xml}");
    assert!(xml.contains("<error message=\"unrunnable"), "{xml}");
    assert!(
        xml.contains("name=\"ok\"></testcase>"),
        "a passing case has no child: {xml}"
    );
}

#[test]
fn cases_travel_with_the_project() {
    let p = project_with(vec![], vec![case("c1", "a", vec![], "a", vec![])]);
    let json = serde_json::to_string(&p).unwrap();
    let back: ProjectSchema = serde_json::from_str(&json).unwrap();
    assert_eq!(back.cases.len(), 1);
    assert_eq!(back.cases[0].id, "c1");
}
