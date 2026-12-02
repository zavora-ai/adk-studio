# Changelog

## 3.0.1

- A Marketplace listing that says what the extension is: an icon, screenshots of the canvas,
  the agent library, findings and tests, and a recording of a conversation with an agent.
- Categories, keywords and links to report a problem.

## 3.0.0

ADK Studio replaces the earlier ADK Rust extension (0.0.x) under the same name.

- **Agents sidebar.** Talk to the agents you built, build with the Builder, and watch what ran
  while you were away, in the editor's secondary side bar.
- **The canvas** as the editor for `studio.project.json`, with changes from outside reviewed on it.
- **51 ready-made agents** in **New Project** and **Add Agents from Library...**.
- **Findings** in the Problems panel and as squiggles, with a **Fix with the Builder** quick fix.
- **Tests** in VS Code's Testing view, replayed from scripted replies at no cost.
- **`@studio`** in the editor's chat, and Studio's MCP server registered for coding agents.
- **Schedules** in the Watch tab, and **Compare with Last Commit (Canvas)**.
- Needs the `adk-studio` 3.0 binary (`cargo install adk-studio`). An older binary is refused with
  a message saying how to update.
