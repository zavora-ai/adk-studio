# Developing the extension

```
npm install
npm run check     # tsc --noEmit, unit tests, esbuild bundle
npm run watch     # rebuild dist/extension.js on change
npm run package   # a .vsix, after the checks and a production bundle
```

Logic with no dependency on the editor lives in `src/core/` (binary lookup, ready line, event
stream parsing, finding path to text range, MCP snippet, webview pages) and is unit tested in
`test/`. To bundle a binary with a platform-specific package, place it at
`bin/<platform>-<arch>/adk-studio` (`adk-studio.exe` on Windows), for example
`bin/darwin-arm64/adk-studio`.

## Trying it in a real editor

`scripts/vscode-smoke.mjs` loads the extension in an installed VS Code with a throwaway profile,
opens a project, and saves screenshots of the project view, the Problems panel and the canvas:

```
SMOKE_OPEN_LATER=1 node scripts/vscode-smoke.mjs <workspace> <workspace>/<project>/studio.project.json <out-dir>
```

It needs the Studio binary built at `../target/debug/adk-studio` (or `SMOKE_BINARY=<path>`) and
Playwright installed in `../ui`. `SMOKE_STEPS=<file.json>` runs your own steps instead of the
default tour: Command Palette commands, typing, keys, clicks inside the canvas frame and
screenshots (the step kinds are listed at the top of the script). `SMOKE_OPEN_LATER=1` opens the
file after the extension has loaded, which is what an installed extension does; without it the
editor restores the file as text before the development extension is known.

## The Marketplace listing

The listing is `README.md`, `CHANGELOG.md` and the `icon`, `galleryBanner`, `description`,
`categories` and `keywords` fields of `package.json`.

- `media/icon.png` is the Marketplace icon (512 x 512). `media/crab.svg` is the activity bar icon.
- The README's screenshots and recording are in `media/listing/`. They are left out of the package
  (`.vscodeignore` lists the media that ships) and shown from GitHub: `npm run package` points the
  README's relative links at `main`, so they must be on `main` before a release that refers to them
  is published. Publish the package it makes with `vsce publish --packagePath <file>.vsix`.
