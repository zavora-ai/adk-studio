## Add a provider key (optional)

Live runs call a model provider, so they need that provider's API key. Scripted runs replay recorded model output and need no key, which means you can build, check and test a project before adding one.

**Set Provider Key** stores a key for Google Gemini, OpenAI or Anthropic in VS Code's secret storage. The extension passes it to the Studio server as an environment variable (`GOOGLE_API_KEY`, `OPENAI_API_KEY` or `ANTHROPIC_API_KEY`) and never writes it to a file.

A key that is already in the environment VS Code was started from is used as it is. This step completes when a key is available either way.
