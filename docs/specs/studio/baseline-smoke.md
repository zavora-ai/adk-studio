# ADK Studio Sprint 0 smoke evidence

This runbook records the current prototype boundary. It is evidence for Sprint
0, not the target API or a production-readiness claim. Update it whenever a
later sprint replaces one of these paths.

## Factual fixtures and refusals

```bash
cargo test -p adk-studio-next --test baseline
cargo test -p adk-studio-next --test migrate --test codegen --test check --test action
```

The baseline test parses both frozen project documents, validates all fourteen
current action configurations against `adk-action`, checks every
machine-readable capability evidence link, and proves stable refusals for:

- a graph with no entry;
- an unsupported remote node;
- an action outside the closed fourteen-type set;
- a missing service;
- a delegation-to-handoff escape;
- legacy fields the importer cannot preserve; and
- a native tool with no emitter.

Fixtures:

- `adk-studio-next/tests/fixtures/baseline/v1_full_surface.json`
- `adk-studio-next/tests/fixtures/baseline/studio_next_full_surface.json`
- `docs/specs/studio-next/capability-baseline.json`

## Generated-project evidence

These checks invoke Cargo on generated projects. They require a Rust toolchain
and network access to the configured dependency registry, but no model key and
no paid model call:

```bash
cargo test -p adk-studio-next --test compile --locked -- \
  --ignored --test-threads=1

cargo test -p adk-studio-next --test run --locked \
  a_missing_key_names_the_variable_it_wanted -- \
  --ignored --exact --test-threads=1

cargo test -p adk-studio-next --test run --locked \
  an_empty_stdin_exits_cleanly -- \
  --ignored --exact --test-threads=1
```

The current generated process protocol is only the inherited four-line
`SESSION`/`TRACE`/`CHUNK`/`RESPONSE` convention. The versioned target protocol
remains Sprint 6 work and is deliberately recorded as missing in the capability
baseline.

### Optional real OpenAI turn

Only this command makes a paid external model call. It requires
`OPENAI_API_KEY`; the test skips with an explicit message when the variable is
absent. Do not paste the key into the command, shell history, fixture, or log.

```bash
cargo test -p adk-studio-next --test run --locked -- \
  --ignored --nocapture --test-threads=1 \
  a_generated_project_serves_a_turn_against_openai
```

It currently uses `gpt-5-mini`, sends one short turn, and requires observable
session, trace, and response/chunk output.

## Standalone API smoke

Build the UI once, then start the in-memory standalone host:

```bash
cd adk-studio-next/ui
npm ci
npm run build
cd ../..
cargo run -p adk-studio-next
```

In another shell:

```bash
curl --fail http://127.0.0.1:8788/studio-next/

curl --fail \
  -H 'content-type: application/json' \
  -d '{"name":"Sprint 0 smoke","start":"workflow"}' \
  http://127.0.0.1:8788/studio-next/api/project/new

curl --fail http://127.0.0.1:8788/studio-next/api/projects
```

The process is intentionally in-memory: a restart removes the smoke project.
The equivalent router flow is automated by:

```bash
cargo test -p adk-studio-next --test api
```

## Enterprise mount smoke

The Enterprise mount is not anonymous. It must reject a request that lacks
`TenantContext` rather than fall back to a shared workspace:

```bash
cargo test -p ep-api routes::studio_next::tests --lib
```

For a database-backed authenticated flow, start disposable local infrastructure
and the API, register/login through the normal console flow, then use the
session cookie—never a JavaScript token—to open `/studio-next/` and create a
project. The database assertions remain a Sprint 3 deliverable; Sprint 0 does
not treat their current absence as passing evidence.

```bash
./scripts/dev.sh start
./scripts/dev.sh status
curl --fail http://localhost:8080/health
curl --fail http://localhost:8080/health/ready
```

## UI regression gate

```bash
cd adk-studio-next/ui
npm ci
npm run verify
npm run build
```

Browser screenshots can confirm that the existing shell renders. They do not
prove generation, inference, publication, or deployment; those claims require
the executable evidence above and the later sprint gates.
