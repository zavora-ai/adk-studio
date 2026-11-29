## Install ADK Studio

One binary, `adk-studio`, serves the canvas, checks projects and exposes tools to coding agents. Install it with cargo:

```
cargo install adk-studio
```

This extension needs version 3.0 or newer. If you have an older one, update it:

```
cargo install adk-studio --force
```

The extension looks for the binary in this order:

1. the `adkStudio.binaryPath` setting,
2. a binary bundled with the extension,
3. `adk-studio` on `PATH`,
4. `~/.cargo/bin/adk-studio`.

If your binary lives somewhere else, choose **Select Studio Binary**. This step completes when a binary is found.
