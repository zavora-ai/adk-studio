# ADK Studio for VS Code

Build AI agents for the [adk-rust](https://github.com/zavora-ai/adk-rust) framework on a canvas, inside your editor.

An ADK Studio project is two plain files in a folder of your workspace: `studio.project.json` (the project) and `studio.layout.json` (canvas positions). This extension runs the `adk-studio` binary over the workspace folder and gives you:

- **Your agents beside your code.** The **Agents** view sits in the editor's secondary side bar, as a tab beside its own Chat. It is one room for everything a project's agents do: **Talk** to the agents you built (each answers as itself, tool calls show as they happen, and a call an agent must ask about is allowed or denied right there), **Build** with the Builder, and **Watch** what ran while you were away and what is waiting for you. It follows the project open in the editor; the number on its tab is how many things wait for you. It opens on its own when a folder with a project opens, when a canvas opens and when you click the crab in the activity bar (turn that off with `adkStudio.openAgentSidebar`). **Open Agent Sidebar** opens it, **Talk to This Agent** opens it on a project.
- **`@studio` in the editor's chat.** Ask `@studio` for a change (for example *@studio add an agent that handles refunds and asks before issuing one*) and the Builder makes it in the project open in the editor, or the workspace's only project. Its steps show as it works, its answer comes back in the chat, and the change lands in `studio.project.json`, where the canvas shows it for review. Follow-ups continue the same Builder conversation, the one in the Agents view's Build tab. VS Code's chat sends nothing until it is set up (signed in to GitHub Copilot, or a model added with your own key); without that, the Build tab does the same.
- **Code handed to your coding agent.** When a change needs code the project file cannot hold (a tool with real logic, a custom integration), the Builder writes the task out instead of guessing. The Build tab shows it with **Send to the editor's chat**, which opens the chat with the task filled in for its agent mode; `@studio` shows it as a block to copy.
- **The agent library.** **New Project** offers 51 ready-made templates (support desks, campaign planners, a book creator, a code reviewer, deep research and more) in one searchable list grouped by category, and **Add Agents from Library...** (Command Palette, or a project's menu in the ADK Studio view) adds a template's agents to a project you have, with an entrypoint and tests of their own. Their suggested first messages appear in the Agents view before a conversation starts.
- **Agents that work on their own.** In the Agents view's Watch tab, schedule a project's agent to run a message at set times (every weekday at 09:00, every hour, a cron pattern). The server the extension starts runs them while the window is open, and anything that needs your approval waits in Watch.
- **The canvas as an editor.** Opening `studio.project.json` shows the node canvas. The file stays an ordinary text document, so undo history, source control diffs and "Reopen Editor With... > Text Editor" keep working.
- **Findings as diagnostics.** What Studio's check reports appears in the Problems panel and as squiggles in the JSON, placed on the field each finding is about. Files Studio cannot load are reported too.
- **Tests in the Testing view.** Each project's test suites and cases appear in VS Code's Testing view and beside the cases in the JSON. Running them replays their scripted replies through Studio (no provider key, no cost); a failure shows the reason and the agent's reply at the case.
- **Changes since the last commit.** **Compare with Last Commit (Canvas)** (in the editor title, the Explorer, the Source Control view and the project view) opens the canvas with the changes marked on the nodes and listed in words: agents renamed or edited and which fields, tool servers and tests added or removed. It reads the commit through git in the workspace folder; the same list is `adk-studio diff` on the command line and `studio_compare` for coding agents.
- **A project view.** The ADK Studio view in the activity bar (the crab) lists the projects of each workspace folder with their revision and findings, plus the files Studio refused.
- **Tools for coding agents.** Studio's MCP server (`studio_workspace`, `studio_read_project`, `studio_describe_project`, `studio_check`, `studio_run_tests`, `studio_talk`, `studio_replay`, `studio_compare`, `studio_test_tool_server`, `studio_library`, `studio_create_project`, `studio_add_template`, `studio_schedules`, `studio_models`, `studio_edit_project`, `studio_write_project`) is registered with the editor for every workspace folder.

## Requirements

- VS Code 1.106 or newer: the Agents view is contributed to the secondary side bar, which earlier versions do not accept.
- The `adk-studio` binary, version 3.0 or newer: `cargo install adk-studio` (Rust 1.95), then put it on `PATH` or set `adkStudio.binaryPath` to it. ADK Studio 1 is refused with a message saying how to update. This extension is published under the earlier ADK Rust extension's ID (`zavora-ai.adk-rust-extension`), so an installed ADK Rust updates to it.
- A provider key only for live runs. Scripted runs need none.

Run **ADK Studio: Get Started** for a guided setup, or **ADK Studio: Check Setup** to see what the extension found.

## Commands

All commands are in the Command Palette under "ADK Studio".

| Command | What it does |
| --- | --- |
| New Project | Creates a project from one of Studio's starts or from the agent library and opens it on the canvas |
| Add Agents from Library... | Adds a library template's agents to a project, with an entrypoint and tests of their own |
| Open Canvas / Open as Text | Opens a project file in the canvas or as JSON |
| Compare with Last Commit (Canvas) | Opens the canvas showing what changed since the last commit |
| Open Agent Sidebar / Talk to This Agent | Opens the Agents view in the secondary side bar, on the active project or the chosen one |
| Talk to Agent in Terminal | Opens a terminal with a conversation with the project's agent (`adk-studio run`), using your stored keys; tool calls it holds for approval are asked about there |
| Check Project | Re-runs Studio's check and reports the findings |
| Open in Browser | Opens the full Studio UI in your browser |
| Set Provider Key | Stores, replaces or removes a Google Gemini, OpenAI or Anthropic key |
| Set Tool Server Credential | Stores, replaces or removes a named credential (for example `GITHUB_TOKEN`) for the MCP tool servers your agents use |
| Copy MCP Configuration | Copies a ready-to-paste MCP server entry for VS Code or for Cursor, Windsurf, Kiro, Claude Code |
| Restart Studio Server / Show Studio Log | For when something is wrong |
| Select Studio Binary... / Check Setup / Get Started | Setup |

### Quick fixes

Every Studio finding in `studio.project.json` offers two quick fixes (the lightbulb, or
`Ctrl+.` / `Cmd+.`):

- **Fix with the Builder** hands that one finding to the builder agent inside Studio. A progress
  notification shows what it is doing (and stops it if you cancel); when it finishes you are told
  what it changed, or why it changed nothing, with **Review on Canvas**. The edit lands in the
  project file, so the open editor and the Problems panel update by themselves. This needs a
  provider key (see Set Provider Key).
- **Show on the canvas** opens the project's canvas.

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `adkStudio.binaryPath` | empty | Path to the `adk-studio` binary. `~` and `${workspaceFolder}` are expanded. Ignored from workspace settings in Restricted Mode. |
| `adkStudio.startupTimeoutSeconds` | `30` | How long to wait for the server to report that it is ready. |
| `adkStudio.openAgentSidebar` | `true` | Open the Agents sidebar on its own: when a folder with a project opens, when a canvas opens and when the ADK Studio view is shown. |

When `adkStudio.binaryPath` is empty the extension uses, in order: a binary bundled at `bin/<platform>-<arch>/` in the extension, `adk-studio` on `PATH`, then `~/.cargo/bin/adk-studio`.

## How the pieces fit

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

- The extension starts `adk-studio --dir <folder> serve --port 0 --json` the first time something needs it: a workspace that contains a project, the project view, the canvas, or a command. The server picks a free loopback port and is stopped when the window closes. If it crashes it is restarted, up to five times in a row with increasing delays.
- The canvas saves through the server to the files on disk. VS Code notices the change and reloads the document. The extension does not relay edits through the webview.
- Edits made on disk, by you or a coding agent, are picked up by the server, which announces them on its event stream. The extension then re-reads the project list and findings.
- Provider keys are kept in VS Code secret storage and passed to the server process as `GOOGLE_API_KEY` (and `GEMINI_API_KEY`), `OPENAI_API_KEY` and `ANTHROPIC_API_KEY`. They are never written to disk or to the log. Tool server credentials are kept the same way under the name you give them and reach tool servers as that environment variable.
- The extension collects no telemetry and makes no network requests other than to the local Studio server.

## Restricted Mode

In an untrusted workspace the extension does not start the server or register the MCP server, because both run a binary over the folder. The canvas, project view and diagnostics say so and offer **Manage Workspace Trust**. `studio.project.json` can still be edited as text.

## Remote windows, dev containers and Codespaces

The extension runs where the workspace is, and the server with it. The webview reaches the server through the address VS Code forwards the port to. The server only answers to host names it knows, and a forwarded host name such as `<name>-<port>.app.github.dev` is only known once the port exists, so in that case the extension restarts the server once on the same port with the host added to `ADK_STUDIO_ALLOWED_HOSTS`. If the forwarded host still changes afterwards, set `ADK_STUDIO_ALLOWED_HOSTS` yourself in the remote environment.

Known limits:

- In the browser (vscode.dev, Codespaces in a browser tab) a private forwarded port needs a sign-in cookie that browsers may block inside an embedded frame. If the canvas stays on "Loading the canvas...", use **Open in Browser**, or make the port public.
- Editor shortcuts work while the canvas has keyboard focus (the canvas hands them back to VS Code), except the ones the canvas uses itself: undo, redo, save, copy, cut, paste and select all act on the canvas.
- In a source control comparison VS Code may open the earlier revision with the canvas editor. That side offers **Compare on the Canvas** (the changes in components, below) and **Open as Text** (the line diff). To always compare as text, set `"workbench.editorAssociations": { "**/studio.project.json": "default" }`.

## Development

```
npm install
npm run check     # tsc --noEmit, unit tests, esbuild bundle
npm run watch     # rebuild dist/extension.js on change
```

Logic with no dependency on the editor lives in `src/core/` (binary lookup, ready line, event stream parsing, finding path to text range, MCP snippet, webview pages) and is unit tested in `test/`. To bundle a binary with a platform-specific package, place it at `bin/<platform>-<arch>/adk-studio` (`adk-studio.exe` on Windows), for example `bin/darwin-arm64/adk-studio`.

### Trying it in a real editor

`scripts/vscode-smoke.mjs` loads the extension in an installed VS Code with a throwaway profile,
opens a project, and saves screenshots of the project view, the Problems panel and the canvas:

```
SMOKE_OPEN_LATER=1 node scripts/vscode-smoke.mjs <workspace> <workspace>/<project>/studio.project.json <out-dir>
```

It needs the Studio binary built at `../target/debug/adk-studio` (or `SMOKE_BINARY=<path>`) and
Playwright installed in `../ui`. `SMOKE_STEPS=<file.json>` runs your own steps instead of the
default tour: Command Palette commands, typing, keys, clicks inside the canvas frame and
screenshots (the step kinds are listed at the top of the script). `SMOKE_OPEN_LATER=1` opens the file after the extension has loaded, which is what an
installed extension does; without it the editor restores the file as text before the development
extension is known.

## License

Apache-2.0
