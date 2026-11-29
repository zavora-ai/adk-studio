// Drive a running Studio and capture what it looks like.
//
//   node scripts/snap.mjs <url> <out-dir> [steps.json]
//
// `steps.json` is a list of steps, each one of:
//   { "shot": "name" }                     full-page screenshot to <out-dir>/name.png
//   { "click": "css or text=..." }         click the first match
//   { "fill": "selector", "value": "..." } type into a field
//   { "type": "text" }                     type into whatever has focus, as keystrokes
//   { "press": "Enter" }                   press a key or chord on the focused element
//   { "reload": true }                     reload the page
//   { "wait": 500 }                        pause, in milliseconds
//   { "theme": "dark" | "light" }          force a colour scheme
//   { "dump": "selector" }                 print the element's text
//   { "exec": "shell command" }            run a command, e.g. to edit a file on disk
//   { "drag": "selector", "to": "selector" } press on one element and release on another
//   { "drag": "selector", "at": [x, y] }   ... or release at a point in the window
//   { "hover": "selector" }                move the pointer over an element
//
// SNAP_WIDTH and SNAP_HEIGHT set the window size (default 1440 by 900).
//
// Uses the installed Chrome so no browser download is needed.
import { chromium } from 'playwright';
import { readFileSync, mkdirSync } from 'node:fs';
import { execSync } from 'node:child_process';

const [url, out, stepsFile] = process.argv.slice(2);
if (!url || !out) {
  console.error('usage: node scripts/snap.mjs <url> <out-dir> [steps.json]');
  process.exit(2);
}
mkdirSync(out, { recursive: true });
const steps = stepsFile ? JSON.parse(readFileSync(stepsFile, 'utf8')) : [{ shot: 'page' }];

const browser = await chromium.launch({ channel: 'chrome' });
const page = await browser.newPage({ viewport: { width: Number(process.env.SNAP_WIDTH ?? 1440), height: Number(process.env.SNAP_HEIGHT ?? 900) }, deviceScaleFactor: 1 });
const problems = [];
page.on('console', (message) => {
  if (message.type() === 'error') problems.push(`console: ${message.text()}`);
});
page.on('pageerror', (error) => problems.push(`page: ${error.message}`));
page.on('response', (response) => {
  if (response.status() >= 400) problems.push(`${response.status()} ${response.url()}`);
});

await page.goto(url);
await page.waitForTimeout(600);
for (const step of steps) {
  try {
  if (step.shot) await page.screenshot({ path: `${out}/${step.shot}.png` });
  else if (step.click) await page.locator(step.click).first().click({ timeout: 5000 });
  else if (step.fill) await page.locator(step.fill).first().fill(step.value ?? '');
  else if (step.reload) await page.reload();
  else if (step.press) await page.keyboard.press(step.press);
  else if (step.type) await page.keyboard.type(step.type);
  else if (step.wait) await page.waitForTimeout(step.wait);
  else if (step.theme) await page.emulateMedia({ colorScheme: step.theme });
  else if (step.dump) console.log(await page.locator(step.dump).first().innerText());
  else if (step.exec) execSync(step.exec, { stdio: 'inherit' });
  else if (step.hover) await page.locator(step.hover).first().hover({ timeout: 5000 });
  else if (step.drag) {
    // A real pointer gesture, in steps, so the canvas sees it move.
    const from = await page.locator(step.drag).first().boundingBox();
    const to = step.to ? await page.locator(step.to).first().boundingBox() : null;
    if (!from || (!to && !step.at)) throw new Error(`nothing to drag: ${JSON.stringify(step)}`);
    const [sx, sy] = [from.x + from.width / 2, from.y + from.height / 2];
    const [tx, ty] = to ? [to.x + to.width / 2, to.y + to.height / 2] : step.at;
    await page.mouse.move(sx, sy);
    await page.mouse.down();
    await page.mouse.move((sx + tx) / 2, (sy + ty) / 2, { steps: 8 });
    await page.mouse.move(tx, ty, { steps: 8 });
    await page.mouse.up();
  }
  } catch (error) {
    // Say which step failed, and leave a picture of the page as it was.
    console.error(`step failed: ${JSON.stringify(step)}`);
    await page.screenshot({ path: `${out}/failed.png` });
    throw error;
  }
}
await browser.close();
for (const problem of problems) console.log(problem);
console.log(`done: ${steps.filter((step) => step.shot).length} screenshot(s) in ${out}`);
