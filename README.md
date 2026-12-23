# ADK Studio

Design, check and run [ADK-Rust](https://github.com/zavora-ai/adk-rust) agents.

A Studio project is two plain files in your workspace. The canvas, the command line and coding
agents all edit the same ones, so a project diffs, reviews and merges like the rest of your code.

```text
support-desk/
  studio.project.json   what the project does (agents, workflows, entrypoints, ...)
  studio.layout.json    where things sit on the canvas
```

> **Status: 3.1**, on [ADK-Rust 3.1](https://crates.io/crates/adk-rust). The 1.x Studio is at the
> `v1.0.1` tag.

## What it does

- **A canvas over files.** Open a workspace folder and edit projects visually. Every save writes
  the files; every change to the files, by anything, shows up on the canvas.
- **Changes from outside are reviewed, not silently applied.** When a coding agent, an editor or
  `git checkout` changes a project file, the canvas marks the steps that were added or edited and
  offers **Keep changes** or **Revert**. If the change collides with an edit of yours, you choose
  which side wins.
- **An agent library to start from.** 51 ready-made templates in 12 categories, from a helpdesk
  team, a campaign planner and a book creator to a contract reviewer, an incident response team
  and a Socratic tutor. Start a project from one, or add one's agents to the project you have; each
  comes with suggested first messages and tests, and runs with a provider key and nothing else.
- **Findings before anything runs.** 76 checks with stable codes (`agent.unreachable`,
  `workflow.cycle_without_exit`, `requirement.credential_undeclared`, ...) run on every change.
  The canvas, `adk-studio check` and the MCP tools report the same list.
- **A builder inside Studio.** Ask for a change in plain language. The builder is an ADK-Rust
  agent that plans, edits the project through the same tools an external agent uses, fixes the
  findings it caused, and stops inside a token budget. You can steer it mid-run or stop it.
- **Run what you designed, and talk to it.** Studio generates a native ADK-Rust 3.1 target,
  builds it and runs it. Hold a conversation in the Console, in a terminal with `adk-studio run`,
  or from a coding agent with `studio_talk`; tool calls show as they happen, and you can steer a
  running turn or stop it. Scripted runs need no provider key.
- **Agents with tools, under your control.** Give an agent an MCP tool server in its inspector,
  press **Test** to see the tools it really offers, and run. Turn on **Ask before using tools** and
  the agent waits for you to allow or deny each call, on every surface. Secrets never enter the
  project file.
- **Tests that say whether a change helped.** Every new project starts with a test. Tests replay
  scripted replies, so they cost nothing; set a baseline and later runs mark regressions. The Tests
  tab, `adk-studio test`, `studio_run_tests` and VS Code's Testing view run the same suites.
- **History that outlives the server.** Conversations, Builder sessions, test results and
  baselines are kept with the workspace, so a restart loses nothing you can read, and the Builder
  picks up a conversation where it left off.
- **Check a fix against the conversation that showed the problem.** `adk-studio replay`,
  `studio_replay` and the Builder replay an earlier conversation on the project as it is now and
  put each old answer beside the new one.
- **Changes since the last commit, on the canvas.** See what changed in a project as renamed
  agents and added tool servers, not as a JSON diff: on the canvas, with `adk-studio diff`, or
  from VS Code's Source Control.
- **Three surfaces, one core.** The UI, the CLI and an MCP server for coding agents are the same
  operations over the same files, and the VS Code extension puts the canvas, findings, tests and a
  terminal conversation in the editor.

## Quick start

Studio compiles the agents it runs, so it needs Rust 1.95 (`rustup toolchain install 1.95.0`).

```bash
cargo install adk-studio
adk-studio new "Support Desk" --template support-helpdesk-team   # creates support-desk/
adk-studio serve --open                                          # the UI, on http://localhost:8788
```

`adk-studio templates` lists the agent library; `adk-studio new <name> --start team` starts from
a blank shape instead.

Set a provider key in the environment Studio starts from to run agents and use the builder.
New projects default to Anthropic:

```bash
export ANTHROPIC_API_KEY=...     # or GEMINI_API_KEY (GOOGLE_API_KEY works too) / OPENAI_API_KEY
```

### Your own endpoint

Point OpenAI or Anthropic at any server that speaks its API (a model on your own machine, a
company or regional gateway, a router) with the variable the provider's own SDKs read:

```bash
export OPENAI_BASE_URL=http://localhost:8000/v1   # vLLM, Ollama, LM Studio, LiteLLM, most gateways
export OPENAI_API_KEY=...                         # any value if the server does not check keys
export ANTHROPIC_BASE_URL=https://gateway.example.com/anthropic   # anything that speaks the Messages API
```

The builder, every agent Studio runs, the preview and an exported project all use it, and
`adk-studio models` (or the model field's suggestions, or `studio_models`) lists the models that
endpoint offers, so you pick an id it has. A few things to know:

- `OPENAI_BASE_URL` includes the `/v1`; `ANTHROPIC_BASE_URL` does not, as with the SDKs.
- Through `OPENAI_BASE_URL`, Studio speaks Chat Completions only, which every compatible server has.
- The library's templates name Claude models; on another endpoint, pick one of its models instead.
  The builder uses `claude-opus-5-5` or `gpt-6.2-sol`; set `ADK_STUDIO_BUILDER_MODEL` to one the
  endpoint offers.
- Provider web search (**Searches the web**) runs on the provider's side, so most compatible
  servers do not offer it.
- Anthropic's key goes only over `https`, or `http` to this machine. A plain `http` address
  elsewhere is refused before anything runs. An OpenAI-compatible server on your network may use
  `http`, but its key then crosses the network unencrypted.

## Command line

Every command takes `--dir <workspace>` (default: the current directory). Commands that report
something take `--json`, with the same fields the HTTP API and the MCP tools return.

| Command | What it does |
| --- | --- |
| `adk-studio serve [--port 8788] [--open] [--json]` | Serve the UI and API. `--port 0` picks a free port; `--json` prints one ready line for tools that start Studio. |
| `adk-studio list` | List the projects in the workspace. |
| `adk-studio new <name> [--start agent\|workflow\|team\|blank] [--template <id>]` | Create a project in its own folder, from a starting shape or a library template. |
| `adk-studio models [--provider anthropic\|gemini\|openai]` | List the models each provider with a key offers, at its own endpoint or the one `OPENAI_BASE_URL` / `ANTHROPIC_BASE_URL` names. |
| `adk-studio templates [words\|id] [--category <key>]` | List the agent library, find templates by words, or show one: its agents, how they work together and what to say to it. |
| `adk-studio schedule list\|add\|pause\|resume\|remove\|run` | Have a project's agent work on its own: `schedule add --cron "0 9 * * 1-5" --timezone Africa/Nairobi --message "Write today's brief"`. Schedules run while a Studio server runs over the workspace. |
| `adk-studio add <template> [--project <project>]` | Add a library template's agents to a project, beside what is there, with an entrypoint and tests of their own. |
| `adk-studio check [project]` | Print findings. Exits 1 if any is an error, so it works as a CI gate. |
| `adk-studio test [project]` | Run the project's tests with their scripted replies: no provider key, no cost. Exits 1 if a case fails. |
| `adk-studio run [project] [-e entrypoint] [-m message]... [--scripted] [--approve all\|none] [--continue <run>]` | Talk to the project's agent. With no `--message` it is an interactive chat; with one or more it sends them in order and exits. Messages can also be piped in, one per line. The first run builds the project. `--continue` picks up an earlier conversation: a new run that is told what was said. |
| `adk-studio tools [project]` | Start each of the project's tool servers and list the tools it offers. Exits 1 if one cannot be reached. |
| `adk-studio replay <run> [--scripted]` | Send an earlier run's messages to the project as it is now and print each old answer beside the new one. Tools that need approval are declined during a replay. |
| `adk-studio diff [project] [--base HEAD]` | What changed in the project since a commit, component by component ("Renamed agent Triage to Intake, and changed its instruction"). The canvas shows the same with File ▸ Compare with last commit. |
| `adk-studio show [project]` | Print a project as a short readable document. |
| `adk-studio mcp` | Serve the workspace to a coding agent as MCP tools over stdio. |

```text
$ adk-studio new "Front desk"
$ adk-studio check
Front desk: no findings
$ adk-studio test
Chat first test (Chat)
  pass  Answers a greeting
Front desk: 1 passed
$ adk-studio run -m "My name is Wanjiru. Reply in five words." -m "What is my name?"
Nice to meet you, Wanjiru!
  [97 tokens of 200000]
Your name is Wanjiru, friend.
  [279 tokens of 200000]
```

A live `run` calls the project's model provider, so it needs that provider's key in the environment
(`ANTHROPIC_API_KEY`, `OPENAI_API_KEY` or `GOOGLE_API_KEY`). `--scripted` runs the same build with a
canned reply and needs none. Tool calls are printed as they happen (`-> name arguments`,
`<- name result`), and `--json` prints one object per turn with the reply, the tool steps and the
tokens spent.

## The agent library

Studio ships 51 templates, kept as data in [`crates/adk-studio/library/`](crates/adk-studio/library/)
and embedded in the binary: marketing (campaign planner, SEO article writer, social content studio,
competitor watch, ...), sales, customer support, visual and creative (visual concept artist, brand
identity studio, storyboard artist), writing and publishing (book creator, children's story
writer, podcast script writer, ...), research and analysis (deep research, fact-checker, market
brief, literature review), business operations, people and HR, engineering (code reviewer, bug
triage team, incident response, release readiness, ...), finance and legal, education and personal
productivity.

Each is a working project, not a sketch: agents with full instructions (what to do, in what order,
what to hand the next agent, what never to invent), the flow they run in (in turn, at the same
time, in a loop, or routed by a model), suggested first messages, and scripted tests. They need a
provider key and nothing to install: the only tools they use are the model provider's own web
search and cards and tables drawn in the conversation. Models are set by role: Opus where the
output is the product, Sonnet for steady middle steps, Haiku for routing.

- **Start a project from one:** the start screen's **Start from the agent library**, `adk-studio
  new <name> --template <id>`, `studio_create_project` with `template`, or **ADK Studio: New
  Project** in VS Code.
- **Add one to a project you have:** Edit ▸ **Add agents from the library…**, `adk-studio add`,
  `studio_add_template`, or **ADK Studio: Add Agents from Library…**. The agents are placed beside
  yours with an entrypoint and tests of their own, names that clash get a number, and you review
  the result like any other change.
- **Ask for it:** the Builder knows the library. "Add a support team" starts from the helpdesk
  template and adapts it.

The suggested first messages are an entrypoint's `starters`; the agent sidebar offers them before a
conversation begins. `cargo test -p adk-studio library` loads every template, builds it, checks it
has no findings and clones it through the template API. The format and the rules for adding one
are in [the library's README](crates/adk-studio/library/README.md).

## Teams and workflows

Three ways to make agents work together, all drawn on the canvas and saved to the same file:

- **Flows** (Sequential, Parallel, Loop, LLM-Conditional agents) run agents in a fixed shape: in turn,
  at the same time, round and round, or routed by a model.
- **Workflows** are graphs of steps: agent steps, action steps (set, transform, switch, loop, merge,
  wait) and routers that choose the next step from what an agent said, a field, a true/false value
  or a round count. Drop a **Router** from the palette, connect it, and label each connection with the
  reply that takes it; `default` catches anything else.
- **Supervisor teams** (ADK-Rust's `adk_agent::TeamSpec`): a lead agent that calls its members like
  tools and carries on with their answers (**Delegate**), passes the conversation to them
  (**Hand off**), or either, per member. Drop **Supervisor team** from the palette, drag from the team
  to the lead and from the lead to each member, and connect an entrypoint to the team. The lead's
  instruction says which member to call for what. Sequential, parallel, router and graph *teams* are
  refused with a finding that names the flow or workflow that does the same job.

## Agents that work on their own

A schedule asks a project's agent a fixed message at set times: a morning competitor brief, a
weekly status report, an hourly check. Add one in the agent sidebar's **Watch** tab (every weekday,
every day or a weekday at a time, every hour, or a cron pattern, in your time zone), with
`adk-studio schedule add`, or with `studio_schedules` from a coding agent.

While a Studio server runs over the workspace (the UI, the VS Code extension or `adk-studio serve`)
it starts each run on time, exactly as `adk-studio run` would. Watch shows when each schedule runs
next and how its last run went, with the run to open. A tool call that needs approval is never
answered for anyone: the run waits, and Watch puts it among the things waiting for you. Schedules
live in `.studio/schedules.json`, next to run history; one server runs them at a time, and times
missed while no server was running are not made up for.

**Deploy** keeps an agent running for other programs to call. It publishes the build Run checked as
a versioned release, then starts it, and the agent goes live only once it starts and answers. On a
standalone Studio it runs on this machine for as long as Studio does. The dialog opens its console
and gives the `curl` command that sends it a message; the reply appears in that console. Deploying
again replaces the running agent, and **Roll back** brings back the one before. Releases and
deployments are kept in memory, so after Studio restarts, run the project once and deploy again.

## Tools for your agents

An agent gets its tools from MCP tool servers. A server belongs to the project, so several agents
can share one. In the canvas, select an agent, open **Tools** in the inspector and choose **Add a
tool server**: pick a common one (Files, Fetch, Memory, GitHub) or enter any command that speaks
MCP over stdio. **Test** starts the server and lists its tools, or tells you why it would not
start. The agent's node shows the servers it has.

Studio works from the workspace folder however it was started, so a relative path in a server's
command or arguments (`./docs`, `scripts/server.py`) is relative to the workspace, the same from the
canvas, `adk-studio run` and a coding agent.

In `studio.project.json` a server is an entry in `toolsets`, referenced from the agent:

```json
"toolsets": {
  "<id>": {
    "id": "<id>", "key": "github", "name": "GitHub", "annotations": {},
    "spec": { "kind": "mcp", "config": {
      "command": "npx",
      "arguments": ["-y", "@modelcontextprotocol/server-github"],
      "credentials": [{ "key": "github_personal_access_token" }]
    } }
  }
}
```

- `command` is one program name or path; everything else goes in `arguments`.
- A credential is a named slot, never a value. When a run starts, Studio reads the slot from its
  own environment under the upper-case name (`GITHUB_PERSONAL_ACCESS_TOKEN`) and passes it to the
  server under that name. The server does not receive your model keys.
- A server that cannot start fails the turn that needed it, with a message naming the server.
- Checks: `toolset.unused`, `toolset.mcp_command_empty`, `toolset.mcp_command_has_arguments`,
  `toolset.mcp_secret_in_arguments`, `toolset.key_duplicate`.

**Remote servers.** Choose **Remote server** to reach a server at an address over streamable HTTP
instead of starting a program. Its headers take their values from credentials, so no token is
written into the project:

```json
"spec": { "kind": "mcp_remote", "config": {
  "url": "https://mcp.example.com/mcp",
  "headers": [{ "name": "Authorization", "credential": { "key": "crm_token" }, "prefix": "Bearer " }]
} }
```

At run time the header is `Authorization: Bearer <value of CRM_TOKEN>`, read from Studio's
environment like any credential. **Test**, `adk-studio tools` and `studio_test_tool_server` connect
and list the server's tools; a refusal shows what the server answered (`HTTP 401 Unauthorized: ...`)
and which credential had no value. Checks: `toolset.mcp_url_empty`, `toolset.mcp_url_invalid`,
`toolset.mcp_url_has_credentials` (a token in the address), `toolset.mcp_url_insecure` (plain http
to another machine), `toolset.mcp_header_invalid`, `toolset.mcp_secret_in_header_prefix`. To try one
locally, `adk-studio mcp --http 8800` serves Studio's own tools at `http://127.0.0.1:8800/mcp`
(set `ADK_STUDIO_MCP_TOKEN` to require a bearer token).

A run whose agents use tool servers lets the generated target start those programs: it may read
files as you can (credential files stay withheld by the OS sandbox) and write only to temporary
and package-cache folders. Runs without tool servers keep the stricter sandbox. Single built-in
tools are not supported yet.

### Asking before a tool runs

Turn on **Ask before using tools** in an agent's Tools section (in the file:
`tool_reliability.confirmation` set to `{"mode": "always"}`) and the agent pauses on every tool
call until someone decides. The call is never made before then.

- **Canvas:** the Console shows the call with its arguments, a box for why not, and **Deny** /
  **Allow**. The topbar counts runs waiting for you. A denied call does not run; the agent is told
  it was declined, with your reason, and carries on.
- **Terminal:** `adk-studio run` asks `Allow <tool> <arguments>? [y/N, or say why not]`. Anything
  but yes is a no, and `no, wrong folder` passes "wrong folder" on as the reason. A run nobody is
  watching (piped input, `--message`, `--json`) denies by default; pass `--approve all` to allow
  every call or `--approve none` to say so explicitly.
- **Coding agents:** `studio_talk` answers with `held: {call_id, name, arguments}` instead of a
  reply. Send `decision: {call_id, allow, reason?}` with the same `run_id` to go on.

**Only some tools.** With the agent-wide switch off, each tool server in the agent's Tools section
has its own **Ask before using its tools**. After **Test** lists the server's tools, untick the ones
that may run without asking; the ticked ones are held. In the file this is `confirmation` on the
agent's reference to the server: `{"mode": "all"}` for every tool from it, or
`{"mode": "tools", "tools": ["create_issue"]}`. A server's tools are only known by asking it, so an
agent that asks before every tool of a server lists that server's tools when its run starts; if the
server cannot be listed then, the agent asks before every tool rather than let a call through.
Check: `agent.tool_confirmation_name_empty`.

### Web search

**Searches the web** (Tools section of the inspector) gives an agent its model provider's own
search: Anthropic's web search (at most five searches a turn), Gemini's Google Search grounding or
OpenAI's web search. It runs on the provider's side, so there is no server to install and no key
beyond the provider's. In the file it is a built-in toolset,
`{"kind": "builtin", "config": {"adapter": "adk_web_search"}}`. Each search shows as a step in the
conversation ("Searching the web for ..." then "Found 5 pages", with the titles and links).
`agent.web_search_provider_unsupported` reports an agent whose provider has no built-in search.
Through `OPENAI_BASE_URL` or `ANTHROPIC_BASE_URL`, search works only if that endpoint offers it.

### Forms and cards

An agent with **Draws forms and cards** switched on (Tools section of the inspector) can answer
with a form or a card instead of prose: ADK-Rust's `adk-surface` render tools, A2UI v0.9.1 on the
`forms` 1.0 catalog. In the file it is a built-in toolset,
`{"kind": "builtin", "config": {"adapter": "adk_surface_genui_forms"}}`, attached like any other.
A form's button names a tool and the fields it fills. When the person sends the form, Studio
checks the values the way the form says (required, number, email, the newest version, a button
the form has) and delivers the call as the next turn. The call is then held for the person, as
ADK-Rust requires ("the press is the request, never the approval"), and runs once they allow it.
Send one with `/form amount=40 copy=yes` in `adk-studio run`, with `form: {surface_id, values}`
in `studio_talk`, or with `POST /runs/{id}/forms`. Checks: `toolset.builtin_unknown`,
`agent.draws_without_model_loop`, `entrypoint.drawn_form_single_turn`.

### Charts and metrics

Under **Draws forms and cards**, **Charts and metrics too** gives the agent the same render tools
on adk-ui's insight catalog: bar, line, area and pie charts, Vega-Lite charts, metrics with their
change and trend, sparklines, progress bars, key-value lists and badges, as well as forms and
cards. The agent puts the numbers in the drawing's data and binds them, and Studio draws the result
in its own look, in both themes, with a **Table** button on every chart that shows every value.
In the file it is the built-in adapter `adk_ui_insight`, used instead of
`adk_surface_genui_forms` (`agent.draws_twice` reports an agent given both). The library's report
summariser and status reporter templates draw with it.

## The agent sidebar

One room for everything a project's agents do, beside the canvas or in VS Code's secondary side
bar (the "ADK Studio" tab next to Chat; the extension needs VS Code 1.106 or later). Open it in a
browser at `http://localhost:8788/?view=room`.

- **Talk** to the project's agents. Each answers as itself, with the colour of its node on the
  canvas; tool steps, held tool calls (Allow / Deny in place) and questions an agent asks appear
  in the conversation. A message sent while a turn is running steers it. Edits made to the project
  by anyone else (a coding agent, an editor, `git checkout`) appear as rows to review or keep.
- **Teach from a reply.** Under any agent reply, **Not right?** asks what the agent should have
  done and hands it to the Builder with the run: the Builder changes the agent, replays the
  conversation on the change (old and new answers side by side), and keeps it as a test when the
  new answer is right. You review the change like any other. **Make this a test** keeps a good
  exchange as a test as it is.
- **Build** with the Builder: the same conversation and plan as the canvas's Builder tab. When a
  change needs code the project file cannot hold (a tool with real logic, a custom integration),
  the Builder does not guess: it writes the task for a coding agent, with the files it touches. In
  VS Code, **Send to the editor's chat** opens the editor's chat with that task filled in.
- **Watch** what happened while you were away: conversations since you last looked, everything
  waiting for you (answerable there), failing tests, and each conversation to open again.

In VS Code the Builder also answers as `@studio` in the editor's own chat: ask it for a change
there and its answer comes back in the chat while the change lands in the project. It continues the
same Builder conversation as the Build tab. VS Code's chat needs to be set up first (signed in to
GitHub Copilot, or a model added with your own key).

The composer sends to an entrypoint or to the Builder ("To"), suggests `@` targets and `/new`,
`/test`, `/stop`, and shows the run's tokens against its ceiling. The room and the canvas Console
share one implementation, so a run is the same wherever you look at it.

Messages are sent with `POST /api/v1/studio/runs/{id}/input?wait=false`, which returns as soon as
the run has taken the message and streams the answer over the run's events. A request held open
for a whole turn could use up the browser's connections to one host when the canvas and the
sidebar are both open, and leave an Allow click queued behind it.

## Run and test history

Runs and test results are kept with the workspace, in its `.studio/` folder (local state that git
ignores), so they outlive the server:

- **Runs:** each run's record, its events and the messages you sent are in `.studio/runs/<run>/`.
  After a restart the Processes list still has them and opening one shows the whole conversation. A
  run that was live when Studio stopped is shown as ended by the restart: its agent process went with
  the server. **Continue it** (in the agent sidebar, `adk-studio run --continue <run>`, or
  `POST /runs/{id}/continue`) starts a new run of the same entrypoint on the project as it is now and
  gives the agent every earlier message and reply first, so it picks up where the conversation was. Runs from `adk-studio run` are listed too. The newest 100 runs
  are kept; **Clear finished** removes the rest from history as well.
- **Builder:** each conversation is in `.studio/builder/<project>/<session>.jsonl`. After a restart
  the Builder tab shows the project's last conversation, and the next message continues it: the
  Builder is told what was said before and reads the project again.
- **Tests:** results and baselines are in `.studio/tests.json`. The Tests tab opens on the last
  results, marked as out of date if the project changed since, and a baseline set yesterday still
  marks today's regressions. The newest 30 runs of each suite are kept, plus any a baseline uses.

`ADK_STUDIO_RUN_HISTORY` chooses what run history keeps (see Configuration).

## For coding agents

Register Studio as an MCP server and your agent can design alongside you:

```json
{ "mcpServers": { "adk-studio": { "command": "adk-studio", "args": ["--dir", ".", "mcp"] } } }
```

Tools: `studio_workspace`, `studio_read_project`, `studio_describe_project`, `studio_check`,
`studio_run_tests`, `studio_talk`, `studio_replay`, `studio_compare`, `studio_test_tool_server`,
`studio_library`, `studio_create_project`, `studio_add_template`, `studio_schedules`,
`studio_models`, `studio_edit_project`, `studio_write_project`. `studio_models` lists the exact
model ids a provider offers at its endpoint. `studio_library` finds ready-made templates and
returns one with its full instructions, so an agent can start from tested agents instead of writing
them from nothing; `studio_schedules` has a project's agent run on its own at set times. `studio_run_tests` replays the project's tests for
free, and `studio_talk` sends a message to the running agent and returns its reply and tool calls,
so an agent can try what it built; the answer's `run_id` continues the conversation.
`studio_edit_project` is the one to reach for: it changes the fields an agent names by path (`set`,
`append`, `remove`) and leaves the rest of the document alone, and a refusal says which path or
field to correct. An agent may also edit `studio.project.json`
directly and call `studio_check` afterwards. Either way the person at the canvas sees the change
as it lands and can keep or revert it. Writes are refused, with nothing changed, when the document
is invalid or the revision has moved on.

## In your editor

`extension/` is a VS Code extension: the canvas as the editor for `studio.project.json` (with
"Reopen With > Text Editor" and normal source-control diffs), findings as diagnostics, a project
view, and MCP registration for the editor's agents. See [extension/README.md](extension/README.md).

## How it fits together

```text
 canvas UI      CLI       MCP server     VS Code extension
     \           |            |               /
      +----------+-----+------+--------------+
                       |
            adk-studio-core   the project document: types, validation, checksums, migration
                       |
              adk-studio      local host: file store, findings, builder, run, HTTP API
                       |
               ADK-Rust 3.1   agents, graph workflows, runner, models
```

- `crates/adk-studio-core` has no ADK or infrastructure dependencies. It defines the project
  document and validates it.
- `crates/adk-studio` is the local host and the `adk-studio` binary. Its file store
  (`workspace_store.rs`) treats the files as the source of truth: revisions live in memory for the
  session, and across sessions your version control is the history.
- `ui/` is the React canvas, embedded in the binary.
- The same server and core are what the ADK-Rust Enterprise Platform mounts over Postgres.

## Building

Requirements: Rust 1.95, Node 20 or later.

```bash
(cd ui && npm ci && npm run build)   # the binary embeds ui/dist
cargo build -p adk-studio
```

ADK-Rust 3.1 and adk-ui 3.0 come from crates.io, and so do the projects Studio generates:
exported code pins `=3.1.0`. To try Studio on an unreleased ADK-Rust, set `ADK_STUDIO_ADK_SOURCE`
to an adk-rust checkout: generated projects then build against it instead of crates.io.

A project whose agent draws forms or charts builds from a second seed, `crates/adk-studio/builder-seed-genui/`,
which adds `adk-surface` with `genui` and `adk-ui` (80 more crates, about 1 GB more build cache, a few minutes on
the first build). Both seeds' `Cargo.lock` files are regenerated with
`scripts/regenerate-seed-locks.sh`, which keeps every version the base lock pins.

### Releasing

The binary embeds the built UI, and generated projects build from the seed locks. A published crate
cannot reach outside its folder, so `scripts/package-release.sh` builds the UI, copies it into
`crates/adk-studio/ui-dist/` (git ignores it) and checks that the package carries the UI, both seed
locks (`crates/adk-studio/seeds/`, kept in step by `scripts/regenerate-seed-locks.sh`) and the
agent library. It does not publish. `adk-studio-core` goes first, then `adk-studio`.

### Tests

```bash
cargo test --workspace                                              # unit and API tests
cargo test -p adk-studio --test compile  -- --ignored               # generated projects compile
cargo test -p adk-studio --test protocol -- --ignored               # generated targets run (some need a provider key)
(cd ui && npm run verify)                                           # types, theme scan, UI tests
(cd extension && npm run check)                                     # extension types, tests, bundle
```

## Configuration

| Variable | Purpose |
| --- | --- |
| `ANTHROPIC_API_KEY`, `GEMINI_API_KEY` / `GOOGLE_API_KEY`, `OPENAI_API_KEY` | Provider keys for runs and for the builder. |
| `OPENAI_BASE_URL`, `ANTHROPIC_BASE_URL` | An endpoint of your own for that provider (see [Your own endpoint](#your-own-endpoint)). Default: the provider's own. |
| `ADK_STUDIO_DIR`, `ADK_STUDIO_PORT`, `ADK_STUDIO_HOST` | Defaults for `--dir`, `--port`, `--host`. |
| `ADK_STUDIO_ALLOWED_HOSTS` | Extra host names the server answers to (comma separated). It answers only to loopback names by default, and takes changes only from its own pages and from tools (the editor extension, the CLI, coding agents), never from another website open in the same browser. |
| `ADK_STUDIO_BUILDER_PROVIDER`, `ADK_STUDIO_BUILDER_MODEL` | Which model the builder uses. Default: the first provider with a key, Anthropic first. |
| `ADK_STUDIO_BUILDER_BUDGET` | Tokens one builder session may spend. Default 400000. |
| `ADK_STUDIO_RUN_BUDGET` | Tokens one run may spend when the request names no ceiling. Default 200000; `none` removes the ceiling. |
| (in the project file) `invocation.turn_timeout` | How long one turn may take before it is stopped. New entrypoints get 10 minutes, enough for a flow of several agents with searches; edits on the canvas keep whatever the file says. |
| `ADK_STUDIO_RUN_HISTORY` | What run history keeps in `.studio/runs/`: `full` (the default), `redacted` (every run and event, without message text, tool arguments or results) or `off`. |
| `STUDIO_BUILD_CACHE` | Where generated targets are built and cached. Default: a folder in the system temp directory. Builds unused for a week and run files older than a day are removed when the server starts. |
| `ADK_STUDIO_UI` | Serve the UI from a folder on disk instead of the embedded one (UI development). |
| `ADK_STUDIO_ADK_SOURCE` | An ADK-Rust checkout that generated projects build against instead of crates.io. |

## License

Apache-2.0. See [LICENSE](LICENSE).
