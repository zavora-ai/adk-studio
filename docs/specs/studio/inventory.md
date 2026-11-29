# Existing Studio: what must not be lost

Measured on `main` at branch point. 23,017 lines Rust (27 files), 47,734 lines
TS/TSX (181 files). This is the carry-over decision for each surface, made from
the code rather than from memory.

## Keep and reuse as-is

| Surface | Size | Why it carries over |
| --- | --- | --- |
| `adk-studio/src/codegen/` | ~12k lines Rust | Emits ADK 2.0.0 that compiles. The audit found no correctness problem here — the gap was expressive range, not output validity. Rewriting it would forfeit the one proven asset. |
| 14 action-node config panels | 8,729 lines | `ActionPanels/*` — HTTP, Database, Email, File, Code, Loop, Merge, Switch, Transform, Set, Wait, RSS, Notification, Trigger. Each is a real, working config surface. Nothing in the audit faults them. |
| 14 action-node canvas renderers | 3,584 lines | `ActionNodes/*`, with the emoji/colour vocabulary the prototype already adopted. |
| `escape.rs` | codegen safety | Rust string/identifier escaping with the Unicode-correct identifier check. Security-relevant; do not re-derive. |
| `keystore.rs` + vault binding | provider keys | Recently landed, backed by the workspace credentials vault. |
| Theme tokens | `styles/theme.css` | The prototype is already built on them. One fix carries over: dark `--controls-border` must be `#2d3748`, not the handle red. |
| Timeline scrubber | 444 lines | Component is sound; it needs `TimeTravelHandle` behind it, which is an addition not a rewrite. |

## Keep the behaviour, rebuild the surface

| Surface | Problem found | Disposition |
| --- | --- | --- |
| `workflowBootstrap.ts` | Correct behaviour (auto-insert a trigger on first drop), wired in 6 places | Keep the rule, express it in the new schema |
| `WalkthroughModal` | Steps carry `duration`; the bar fills on a timer, so it completes whether you built anything or not | Replace with state predicates |
| `TemplateWalkthroughModal` | Describes a template's contents; finished the moment it opens | Fold into the guide |
| `NewProjectModal` | Exists, but there is no first-run path to it and no from-scratch flow | Replace with the three-path start screen |
| `TestConsole` + `DebugPanel` | Interactive chat only — no case, no expectation, no score | Keep as the interactive surface; add Tests alongside, do not merge |
| `DeployModal` | One URL field for four different destinations | Split by destination |
| `SettingsModal` | Fixed 620px, 5 tabs, already crowded | Becomes Project services with room to grow |

## Do not carry over

| Item | Reason |
| --- | --- |
| `workflow: WorkflowSchema` (singular) | The structural blocker. A project must hold many workflows plus a team. |
| Template TS catalog + 2 JSON files + 197-row DB catalog | Three disjoint systems. One format, decided before the format is written. |
| `generate_runner_builder`'s missing `.artifact_service()` | Documented as Requirement 1.2, never emitted. `LoadArtifactsTool` therefore fails at first call with "ArtifactService not available". |
| Hardcoded `'enrichment'` subgraph child | Every composition dropped the same graph. |

## Known defects to fix in the port, not inherit

1. `.artifact_service()` never emitted (above).
2. `adk-telemetry` declared in `[workspace.dependencies]`, consumed by no crate.
3. `MeteringService::calculate_cost` falls back to $1/$3 per million for any
   unlisted model, so local Ollama bills as paid. Should return `None`.
4. Dark `--controls-border: #e94560` puts a saturated red ring on resting chrome.
5. CI `pull_request` trigger lacks `types:`, so retargeted PRs get no checks.
