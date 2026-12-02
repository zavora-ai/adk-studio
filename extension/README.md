# ADK Rust for VS Code

[![Version](https://img.shields.io/visual-studio-marketplace/v/zavora-ai.adk-rust-extension?label=version)](https://marketplace.visualstudio.com/items?itemName=zavora-ai.adk-rust-extension)
[![Installs](https://img.shields.io/visual-studio-marketplace/i/zavora-ai.adk-rust-extension)](https://marketplace.visualstudio.com/items?itemName=zavora-ai.adk-rust-extension)
[![License](https://img.shields.io/badge/license-Apache%202.0-blue)](https://github.com/zavora-ai/adk-studio/blob/main/LICENSE)

**Design AI agents on a canvas, talk to them beside your code, and run them as native Rust programs.**

![ADK Studio in VS Code: a help desk team of agents on the canvas, and a conversation with them in the Agents sidebar](media/listing/hero.png)

This extension puts **ADK Studio** inside VS Code. ADK Studio is a visual workbench for
[ADK-Rust](https://github.com/zavora-ai/adk-rust), an open-source Rust framework for building AI
agents. You describe what your agents do: their instructions, the tools they may use, and who hands
work to whom. Studio turns that into a real Rust program, compiles it and runs it. Most agents need
no code at all.

> **New to AI agents?** An agent is an AI model with a job: instructions to follow, and tools it may
> use, such as searching the web, calling an API or drawing a chart. Several agents can work as a
> team, the way a help desk passes a question to billing or to tech support. ADK Studio lets you
> put those teams together, try them out and test them, without leaving your editor.

## What you can do

### Start from 51 ready-made agents

A help desk team, a campaign planner, a contract reviewer, a deep-research team, a Socratic tutor
and 46 more, in 12 categories. Each comes with suggested first messages and tests, and runs with
nothing but a model provider key. Run **ADK Studio: New Project** and pick one.

![The agent library: 51 templates grouped by category, searchable from the Command Palette](media/listing/library.png)

### See how your agents fit together

Open a project and it appears on a canvas: the agents, the tools they use and the routes between
them. A project is two plain files in your repository, `studio.project.json` and
`studio.layout.json`, so it diffs, reviews and merges like the rest of your code. The canvas edits
the same file you can open as text.

![The Campaign Planner workflow on the canvas, with the market researcher's model, instruction and web search in the inspector](media/listing/canvas.png)

### Talk to them beside your code

The **Agents** sidebar is where you talk to the agents you built. Each one answers as itself, every
tool call shows as it happens, and agents can draw charts, tables and forms right in the
conversation. Turn on **Ask before using tools** and you allow or deny each call first.

![Talking to a project status agent: it writes the weekly report and draws progress bars in the conversation](media/listing/talk.gif)

### Catch problems before anything runs

Studio runs 76 checks on every change: an agent nothing can reach, a workflow that never ends, a
tool that needs a credential the project never declared. Findings show in the Problems panel and
as squiggles in the file, and the **Fix with the Builder** quick fix repairs one for you.

![Studio findings in the Problems panel and the project view, with the Fix with the Builder quick fix in studio.project.json](media/listing/findings.png)

### Test without spending a token

Every project starts with tests. They replay scripted replies, so they run in VS Code's Testing
view in seconds, with no API key and no cost.

![Every project's tests passing in VS Code's Testing view, with a mark beside each case in the file](media/listing/tests.png)

### Ask for changes in plain words

Type `@studio add an agent that handles refunds and asks before issuing one` in the editor's chat,
or ask in the **Build** tab of the Agents sidebar. Studio's own builder agent makes the change,
fixes anything it broke, and the canvas shows you what changed so you can keep it or undo it.

### Bring your coding agent

The extension registers Studio's MCP server with VS Code, so an agent in the editor's chat can read,
check, test, talk to and edit your projects. **Copy MCP Configuration** gives you the same server
for Cursor, Windsurf, Kiro or Claude Code.

### Let agents work on their own

In the **Watch** tab, schedule an agent to run at set times: every weekday at 09:00, every hour, or
any cron pattern. Anything that needs your approval waits there for you.

### See what changed since your last commit

**Compare with Last Commit (Canvas)** marks the changed agents on the canvas and lists the changes
in words (an agent renamed, a tool server added, a test removed) instead of a JSON diff.

## Get started

1. **Install Rust 1.95.** Studio compiles the agents it runs into native programs. With
   [rustup](https://rustup.rs): `rustup toolchain install 1.95.0`.
2. **Install ADK Studio:** `cargo install adk-studio`.
3. **Create a project.** Open a folder, run **ADK Studio: New Project** from the Command Palette and
   pick a template. The canvas opens, and the Agents sidebar beside it.
4. **Add a model key** to talk to agents live. **ADK Studio: Set Provider Key** stores a Google
   Gemini, OpenAI or Anthropic key in VS Code's secret storage. Tests and scripted runs need no key.

**ADK Studio: Get Started** walks you through these steps, and **ADK Studio: Check Setup** shows
anything that is missing.

**Models.** Google Gemini, OpenAI and Anthropic, or any OpenAI- or Anthropic-compatible server such
as Ollama, vLLM, LM Studio or LiteLLM: set `OPENAI_BASE_URL` or `ANTHROPIC_BASE_URL` in the
environment VS Code starts from.

**Requirements.** VS Code 1.106 or newer, and the `adk-studio` binary 3.0 or newer on `PATH` (or
set `adkStudio.binaryPath`).

**Coming from ADK Rust 0.0.x?** This release replaces it with ADK Studio. Install the 3.0 binary
with `cargo install adk-studio`; an older `adk-studio` is refused with a message saying how to
update.

**Privacy.** The extension collects no telemetry and talks only to the Studio server it starts on
your machine. Your agents talk to the model provider you choose. Keys stay in VS Code's secret
storage and are never written to disk.

## Reference

### Commands

All commands are in the Command Palette under "ADK Studio".

| Command | What it does |
| --- | --- |
| New Project | Creates a project from a template or a blank start and opens it on the canvas |
| Add Agents from Library... | Adds a template's agents to a project you have, with an entrypoint and tests of their own |
| Open Canvas / Open as Text | Opens a project file on the canvas or as JSON |
| Compare with Last Commit (Canvas) | Opens the canvas showing what changed since the last commit |
| Open Agent Sidebar / Talk to This Agent | Opens the Agents sidebar, on the active project or the one you choose |
| Talk to Agent in Terminal | Talks to a project's agent in a terminal (`adk-studio run`) |
| Check Project | Runs Studio's checks again and reports the findings |
| Open in Browser | Opens the full Studio UI in your browser |
| Set Provider Key | Stores, replaces or removes a Gemini, OpenAI or Anthropic key |
| Set Tool Server Credential | Stores a credential (for example `GITHUB_TOKEN`) for the MCP tool servers your agents use |
| Copy MCP Configuration | Copies an MCP server entry for VS Code, Cursor, Windsurf, Kiro or Claude Code |
| Restart Studio Server / Show Studio Log | For when something is wrong |
| Select Studio Binary... / Check Setup / Get Started | Setup |

Every finding in `studio.project.json` offers two quick fixes (`Cmd+.` / `Ctrl+.`): **Fix with the
Builder**, which hands that finding to the builder agent and tells you what it changed, and **Show
on the canvas**.

`@studio` in the editor's chat needs the chat to be set up (signed in to GitHub Copilot, or a model
added with your own key). Without that, the Build tab of the Agents sidebar does the same.

### Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `adkStudio.binaryPath` | empty | Path to the `adk-studio` binary. `~` and `${workspaceFolder}` are expanded. Ignored from workspace settings in Restricted Mode. |
| `adkStudio.startupTimeoutSeconds` | `30` | How long to wait for the server to report that it is ready. |
| `adkStudio.openAgentSidebar` | `true` | Open the Agents sidebar on its own when a folder with a project opens, when a canvas opens and when the ADK Studio view is shown. |

When `adkStudio.binaryPath` is empty the extension uses, in order: a binary bundled at
`bin/<platform>-<arch>/` in the extension, `adk-studio` on `PATH`, then `~/.cargo/bin/adk-studio`.

### How it works

```
VS Code                                   adk-studio (one per workspace folder)
---------------------------------------   -------------------------------------------
canvas editor (webview with a frame) ---> web UI   <url>?embed=vscode&project=<id>
Agents view (secondary side bar) ------> web UI   <url>?view=room&embed=vscode&project=<id>
project view, diagnostics, status bar --> HTTP API /api/v1/studio/workspace, .../check
                                      <-- event stream /api/v1/studio/workspace/events
@studio (editor's chat participant) ---> HTTP API /api/v1/studio/builder/sessions
editor's agent (MCP) ------------------>  adk-studio --dir <folder> mcp   (stdio)
                                          both read and write the files on disk
```

- The extension starts `adk-studio --dir <folder> serve --port 0 --json` the first time something
  needs it. The server listens on a free loopback port and stops when the window closes. If it
  crashes it is restarted, up to five times in a row with increasing delays.
- The canvas saves through the server to the files on disk, and VS Code reloads the document. Edits
  made on disk, by you or a coding agent, reach the canvas, the project view and the findings
  through the server's event stream.
- Provider keys reach the server process as `GOOGLE_API_KEY` (and `GEMINI_API_KEY`),
  `OPENAI_API_KEY` and `ANTHROPIC_API_KEY`, and tool server credentials under the name you give
  them. They are never written to disk or to the log.

### Restricted Mode

In an untrusted workspace the extension does not start the server or register the MCP server,
because both run a binary over the folder. The canvas, project view and diagnostics say so and
offer **Manage Workspace Trust**. `studio.project.json` can still be edited as text.

### Remote windows, dev containers and Codespaces

The extension and its server run where the workspace is, and the canvas reaches the server through
the port VS Code forwards. A forwarded host name such as `<name>-<port>.app.github.dev` is added to
`ADK_STUDIO_ALLOWED_HOSTS` automatically; if it changes later, set that variable yourself in the
remote environment.

- In a browser (vscode.dev, Codespaces in a tab) a private forwarded port may need a sign-in cookie
  that the browser blocks inside a frame. If the canvas stays on "Loading the canvas...", use
  **Open in Browser**, or make the port public.
- While the canvas has keyboard focus, undo, redo, save, copy, cut, paste and select all act on the
  canvas; other editor shortcuts reach VS Code.
- To always compare `studio.project.json` as text in source control, set
  `"workbench.editorAssociations": { "**/studio.project.json": "default" }`.

## Development and feedback

ADK Studio is open source under Apache-2.0:
[github.com/zavora-ai/adk-studio](https://github.com/zavora-ai/adk-studio). Report a problem or
ask for something in its [issues](https://github.com/zavora-ai/adk-studio/issues). Building and
testing the extension is described in
[extension/DEVELOPMENT.md](https://github.com/zavora-ai/adk-studio/blob/main/extension/DEVELOPMENT.md).
