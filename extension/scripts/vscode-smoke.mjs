// Load the extension in a real VS Code and capture what it shows.
//
//   node scripts/vscode-smoke.mjs <workspace> <file-to-open> <out-dir> [vscode-executable]
//
// SMOKE_BINARY   the Studio binary to use (default ../target/debug/adk-studio)
// SMOKE_CONSOLE  print console errors and warnings from every frame
// SMOKE_STEPS    a JSON file of steps to run instead of the default tour. A step is one of
//                {"command": "ADK Studio: New Project"}   run from the Command Palette
//                {"type": "text"}  {"key": "Enter"}  {"wait": 1500}  {"shot": "name"}
//                {"exec": "shell command", "name": "out"} (its output to <name>.txt)
//                {"frameDump": "part of a frame's URL", "name": "out"} (the frame's text to <name>.txt)
//                {"frameClick": "part of a frame's URL", "selector": "css"} (element.click() inside it)
//                {"frameEval": "part of a frame's URL", "js": "return ...", "name": "out"} (its value to <name>.txt)
//                {"click": "text on screen"}  {"frame": "embed=vscode", "selector": "css"}  {"dump": "name"} (visible text to <name>.txt)
//
// Uses a throwaway profile and extensions folder in the temp directory, so it never
// touches the editor you work in. Needs the UI package's Playwright install.
import { chromium } from '../../ui/node_modules/playwright/index.mjs';
import { execSync, spawn } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const [workspace, file, out, executable = '/Applications/Visual Studio Code.app/Contents/MacOS/Code'] = process.argv.slice(2);
if (!workspace || !file || !out) {
  console.error('usage: node scripts/vscode-smoke.mjs <workspace> <file-to-open> <out-dir> [vscode-executable]');
  process.exit(2);
}
const extension = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const binary = process.env.SMOKE_BINARY ?? resolve(extension, '../target/debug/adk-studio');
// The editor opens a socket inside its profile folder, and a socket path has
// a hard length limit, so the profile lives in a short temp path.
const profile = mkdtempSync(join(tmpdir(), 'adks-'));
mkdirSync(join(profile, 'User'), { recursive: true });
writeFileSync(join(profile, 'User', 'settings.json'), JSON.stringify({
  'adkStudio.binaryPath': binary,
  'security.workspace.trust.enabled': false,
  'workbench.startupEditor': 'none',
  'workbench.colorTheme': process.env.SMOKE_THEME ?? 'Default Dark Modern',
  'telemetry.telemetryLevel': 'off',
  'update.mode': 'none',
  'window.newWindowDimensions': 'default',
  // In-window dialogs, so a screenshot can show them.
  'window.dialogStyle': 'custom',
  'chat.commandCenter.enabled': false,
}, null, 2));

// An inherited ELECTRON_RUN_AS_NODE would make the editor start as plain Node.
const env = { ...process.env };
delete env.ELECTRON_RUN_AS_NODE;
for (const key of Object.keys(env)) if (key.startsWith('VSCODE_')) delete env[key];

// The editor exits if it is started under a Node inspector, which is how
// Playwright launches Electron apps. So start it normally with a debugging
// port and attach to that instead.
const port = 9300 + Math.floor(Math.random() * 500);
// SMOKE_OPEN_LATER=1 starts with no file, so the first open happens after the
// extension has loaded, as it does for an installed extension.
const child = spawn(executable, [
  workspace, ...(process.env.SMOKE_OPEN_LATER ? [] : [file]),
  `--extensionDevelopmentPath=${extension}`,
  `--user-data-dir=${profile}`,
  `--extensions-dir=${join(profile, 'ext')}`,
  `--remote-debugging-port=${port}`,
  '--skip-welcome', '--skip-release-notes', '--disable-workspace-trust', '--disable-updates', '--new-window',
], { env, stdio: 'ignore' });
let browser;
for (let attempt = 0; attempt < 40 && !browser; attempt += 1) {
  await new Promise((done) => setTimeout(done, 500));
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`).catch(() => undefined);
}
if (!browser) {
  child.kill();
  console.error('the editor did not open a debugging port');
  process.exit(1);
}
let window;
for (let attempt = 0; attempt < 40 && !window; attempt += 1) {
  await new Promise((done) => setTimeout(done, 500));
  window = browser.contexts().flatMap((context) => context.pages())
    .find((page) => page.url().includes('workbench'));
}
if (!window) {
  child.kill();
  console.error('the editor window did not appear');
  process.exit(1);
}
// Errors from any frame of the window, webviews included, so a failure in a
// framed page is not silent.
if (process.env.SMOKE_CONSOLE) {
  window.on('console', (message) => {
    if (message.type() === 'error' || message.type() === 'warning') console.log(`console ${message.type()}: ${message.text()}`);
  });
  window.on('pageerror', (error) => console.log(`page error: ${error.message}`));
}
const app = {
  close: async () => {
    await browser.close().catch(() => {});
    child.kill();
    rmSync(profile, { recursive: true, force: true });
  },
};
const shot = async (name, waitMs) => {
  await window.waitForTimeout(waitMs);
  await window.screenshot({ path: join(out, `${name}.png`) });
  console.log(`captured ${name}`);
};
await shot('vscode-1-opened', 9000);
const palette = async (command) => {
  await window.keyboard.press('F1');
  await window.waitForTimeout(600);
  await window.keyboard.type(command);
  await window.waitForTimeout(900);
  await window.keyboard.press('Enter');
};
if (process.env.SMOKE_STEPS) {
  for (const step of JSON.parse(readFileSync(process.env.SMOKE_STEPS, 'utf8'))) {
    if (step.command) await palette(step.command);
    else if (step.type !== undefined) await window.keyboard.type(step.type);
    else if (step.key) await window.keyboard.press(step.key);
    else if (step.wait) await window.waitForTimeout(step.wait);
    else if (step.shot) await shot(step.shot, step.after ?? 300);
    else if (step.click) {
      await window.getByText(step.click, { exact: step.exact ?? false }).first().click({ timeout: 5000 })
        .catch((error) => console.log(`could not click "${step.click}": ${error.message.split('\n')[0]}`));
    } else if (step.frame) {
      // Click inside a nested frame (the canvas), found by part of its URL.
      const frame = window.frames().find((candidate) => candidate.url().includes(step.frame));
      if (!frame) console.log(`no frame matching "${step.frame}"`);
      else {
        await frame.locator(step.selector ?? 'body').first().click({ timeout: 5000, position: step.at })
          .catch((error) => console.log(`could not click in frame: ${error.message.split('\n')[0]}`));
      }
    } else if (step.exec) {
      // A shell command, e.g. to inspect what the extension started.
      try {
        writeFileSync(join(out, `${step.name ?? 'exec'}.txt`), execSync(step.exec, { encoding: 'utf8' }));
      } catch (error) {
        console.log(`exec failed: ${error.message.split('\n')[0]}`);
      }
    } else if (step.frameClick) {
      // Click an element from inside a nested frame's page: no coordinates or
      // focus involved, so it separates input delivery from the page's logic.
      const frame = window.frames().find((candidate) => candidate.url().includes(step.frameClick));
      const clicked = frame
        ? await frame.evaluate((selector) => {
          const element = document.querySelector(selector);
          if (element instanceof HTMLElement) { element.click(); return true; }
          return false;
        }, step.selector).catch(() => false)
        : false;
      if (!clicked) console.log(`frameClick found nothing for ${step.selector}`);
    } else if (step.frameEval) {
      // Run a snippet inside a nested frame's page; its value goes to <name>.txt.
      const frame = window.frames().find((candidate) => candidate.url().includes(step.frameEval));
      const value = frame
        ? await frame.evaluate((code) => String(new Function(code)()), step.js).catch((error) => `error: ${error.message}`)
        : 'no such frame';
      if (step.name) writeFileSync(join(out, `${step.name}.txt`), value);
    } else if (step.frameDump) {
      // The visible text of a nested frame (a webview's page), to <name>.txt.
      const frame = window.frames().find((candidate) => candidate.url().includes(step.frameDump));
      const text = frame ? await frame.evaluate(() => document.body.innerText).catch((error) => `error: ${error.message}`) : 'no such frame';
      const urls = window.frames().map((candidate) => candidate.url()).join('\n');
      writeFileSync(join(out, `${step.name ?? 'frame'}.txt`), `${text}\n\n--- frames ---\n${urls}\n`);
    } else if (step.dump) {
      writeFileSync(join(out, `${step.dump}.txt`), await window.evaluate(() => document.body.innerText));
    }
  }
  await app.close();
  console.log('done');
  process.exit(0);
}
// The ADK Studio view in the activity bar.
await window.keyboard.press('F1');
await window.waitForTimeout(600);
await window.keyboard.type('View: Show ADK Studio');
await window.waitForTimeout(900);
await shot('vscode-2-command-palette', 300);
await window.keyboard.press('Enter');
await shot('vscode-3-view', 2500);
// The Problems panel, where findings should be listed.
await window.keyboard.press('F1');
await window.waitForTimeout(500);
await window.keyboard.type('View: Focus Problems');
await window.waitForTimeout(700);
await window.keyboard.press('Enter');
await shot('vscode-4-problems', 2000);
// Close everything and reopen the file through Quick Open: this is how the
// default editor association is exercised once the extension is loaded.
await window.keyboard.press('F1');
await window.waitForTimeout(500);
await window.keyboard.type('View: Close All Editors');
await window.waitForTimeout(700);
await window.keyboard.press('Enter');
await window.waitForTimeout(800);
await window.keyboard.press(process.platform === 'darwin' ? 'Meta+P' : 'Control+P');
await window.waitForTimeout(600);
await window.keyboard.type('studio.project.json');
await window.waitForTimeout(900);
await window.keyboard.press('Enter');
await shot('vscode-6-reopened', 9000);
// The canvas, opened explicitly in case the file came up as text.
await window.keyboard.press('F1');
await window.waitForTimeout(500);
await window.keyboard.type('ADK Studio: Open Canvas');
await window.waitForTimeout(800);
await window.keyboard.press('Enter');
await shot('vscode-5-canvas', 9000);
await app.close();
console.log('done');
