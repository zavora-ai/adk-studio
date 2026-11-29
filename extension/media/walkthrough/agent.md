## Connect your coding agent

`adk-studio --dir <folder> mcp` is an MCP server with tools to list the workspace, read, describe and check a project, and create or write one:

`studio_workspace`, `studio_read_project`, `studio_describe_project`, `studio_check`, `studio_create_project`, `studio_write_project`

In editors with MCP provider support (VS Code 1.101 and newer) the extension registers this server for every workspace folder. It appears as **ADK Studio** in the MCP server list, where you start it and allow its tools.

For other agents and editors, such as Cursor, Windsurf, Kiro or Claude Code, choose **Copy MCP Configuration** and paste the snippet into the agent's MCP settings file.

Because projects are plain files, an agent can also edit `studio.project.json` directly. Studio turns each edit into a revision, and its findings appear in the Problems panel.
