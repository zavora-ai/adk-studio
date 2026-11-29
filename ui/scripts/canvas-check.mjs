#!/usr/bin/env node
/** Canvas interaction check.
 *
 *  Every unit test passed while pan, node drag and palette drop were all
 *  completely dead: the window listeners had captured a closure from the render
 *  before the gesture started, so they read `idle` forever. Nothing short of
 *  driving a real pointer catches that, which is why this exists.
 *
 *  Usage: node scripts/canvas-check.mjs [url]
 */
import { chromium } from 'playwright';

const URL = process.argv[2] ?? 'http://127.0.0.1:8791/studio-next/';
const results = [];
const check = (name, pass, detail = '') => {
  results.push({ name, pass, detail });
  console.log(`${pass ? '  ok  ' : ' FAIL '} ${name}${detail ? '  — ' + detail : ''}`);
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 950 } });
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));

await page.goto(URL);
await page.waitForTimeout(400);
check('the first-run tutorial appears',
  (await page.getByRole('dialog', { name: 'Welcome to ADK Studio!' }).count()) === 1);
await page.getByRole('button', { name: 'Skip for now' }).click();
await page.reload();
await page.waitForTimeout(300);
check('dismissed tutorial stays dismissed', (await page.getByRole('dialog').count()) === 0);
// Creation is one screen now: name it, choose a start, create. A unique name
// keeps re-runs from colliding with a project the last run left behind.
await page.locator('.field input').fill(`canvas check ${process.pid}`);
// A workflow start, because these checks drive the workflow plane.
await page.locator('.paths > .path', { hasText: 'A multi-step workflow' }).click();
await page.waitForTimeout(200);
await page.locator('.startbar .btn').click();
await page.waitForTimeout(900);
check('a workflow start creates the canonical runnable sequence',
  (await page.locator('.node .title', { hasText: 'Research → write' }).count()) === 1
  && (await page.locator('.node .title', { hasText: 'Researcher' }).count()) === 1
  && (await page.locator('.node .title', { hasText: 'Writer' }).count()) === 1);

// The remaining checks intentionally exercise the full legacy canvas mutation
// surface (actions, attachments, teams and nested scopes). Canonical projects
// have their own contract tests and expose only the currently supported
// authoring subset, so mixing their storage shape into these assertions would
// make a canvas failure look like a persistence-format failure.
const legacyCanvasName = `canvas interactions ${process.pid}`;
await page.evaluate(async (name) => {
  const response = await fetch('/studio-next/api/project/new', {
    method: 'POST',
    credentials: 'include',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ name, start: 'workflow' }),
  });
  if (!response.ok) throw new Error(`legacy canvas fixture failed (${response.status})`);
  const created = await response.json();
  localStorage.setItem('studio-next.project', created.id);
}, legacyCanvasName);
await page.reload();
await page.getByText(legacyCanvasName, { exact: true }).click();
await page.locator('.viewport').waitFor({ state: 'visible', timeout: 5_000 });

const transform = () => page.evaluate(() => document.querySelector('.viewport').style.transform);
const tileBox = async (name, category) => {
  if (category) {
    await page.locator('.pf', { hasText: category }).click();
    await page.waitForTimeout(180);
  }
  return page.locator('.ptile', { hasText: name }).first().boundingBox();
};

// ---- pan ----
const t0 = await transform();
await page.mouse.move(900, 600);
await page.mouse.down();
await page.mouse.move(1000, 660, { steps: 8 });
await page.waitForTimeout(120);
const t1 = await transform();
await page.mouse.up();
check('dragging the background pans', t0 !== t1, `${t0} -> ${t1}`);

// ---- zoom about the pointer ----
await page.mouse.move(900, 500);
await page.mouse.wheel(0, -300);
await page.waitForTimeout(150);
check('the wheel zooms', (await transform()).includes('scale(1.1)'));

// ---- node drag ----
const node = page.locator('.node').first();
const nb = await node.boundingBox();
await page.mouse.move(nb.x + 60, nb.y + 12);
await page.mouse.down();
await page.mouse.move(nb.x + 220, nb.y + 140, { steps: 10 });
await page.waitForTimeout(200);
await page.mouse.up();
await page.waitForTimeout(250);
const nb2 = await node.boundingBox();
check('a node can be dragged', nb.x !== nb2.x || nb.y !== nb2.y, `${nb.x},${nb.y} -> ${nb2.x},${nb2.y}`);

// ---- drop a node on empty canvas ----
const before = await page.locator('.node').count();
let tb = await tileBox('HTTP', 'Integration');
await page.mouse.move(tb.x + 40, tb.y + 12);
await page.mouse.down();
await page.mouse.move(950, 720, { steps: 10 });
await page.waitForTimeout(180);
check('a ghost follows the pointer', (await page.locator('.ghost').count()) === 1);
check('a dropmark shows where it lands', (await page.locator('.dropmark').count()) === 1);
// The prototype showed no label for a plain canvas placement.
check('no label on a plain canvas drop', (await page.locator('.ghost .why').count()) === 0);
await page.mouse.up();
await page.waitForTimeout(400);
check('dropping creates the node', (await page.locator('.node').count()) === before + 1);

// ---- attach onto an agent ----
const agent = page.locator('.node', { hasText: 'Agent' }).first();
const agentLabel = await agent.locator('.title').innerText();
const ab = await agent.boundingBox();
tb = await tileBox('PII Redactor', 'Guardrails');
await page.mouse.move(tb.x + 40, tb.y + 12);
await page.mouse.down();
await page.mouse.move(ab.x + 80, ab.y + 20, { steps: 10 });
await page.waitForTimeout(200);
check('an agent marks itself as a target', (await agent.getAttribute('class')).includes('target'));
await page.mouse.up();
await page.waitForTimeout(400);
const tools = await page.evaluate(async (label) => {
  const id = localStorage.getItem('studio-next.project');
  for (let attempt = 0; attempt < 10; attempt += 1) {
    const d = await (await fetch(`/studio-next/api/project?project=${id}`)).json();
    const keys = d.workflows.main.nodes
      .find((n) => n.kind === 'agent' && n.label === label).tools.map((t) => t.key);
    if (keys.includes('guard_pii')) return keys;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  return [];
}, agentLabel);
check('the tool is actually attached', tools.includes('guard_pii'), tools.join(','));

// ---- refusal states, in the prototype's words ----
const remoteWhy = async (target) => {
  tb = await tileBox('Load Artifact', 'Artifacts');
  await page.mouse.move(tb.x + 40, tb.y + 12);
  await page.mouse.down();
  await page.mouse.move(target.x + 80, target.y + 20, { steps: 8 });
  await page.waitForTimeout(180);
  const why = (await page.locator('.ghost .why').count())
    ? await page.locator('.ghost .why').innerText()
    : '';
  await page.keyboard.press('Escape');
  await page.mouse.up();
  await page.waitForTimeout(200);
  return why;
};
const startBox = await page.locator('.terminal').first().boundingBox();
check('refusing says where it belongs', (await remoteWhy(startBox)) === 'drop on an agent');

// ---- drop on a wire ----
const wires = await page.locator('path.wire').count();
const hb = await page.locator('path.wirehit').first().boundingBox();
tb = await tileBox('Set', 'Data');
await page.mouse.move(tb.x + 40, tb.y + 12);
await page.mouse.down();
await page.mouse.move(hb.x + hb.width / 2, hb.y + hb.height / 2, { steps: 12 });
await page.waitForTimeout(200);
check('a wire drop offers to insert', (await page.locator('.ghost .why').innerText()) === 'insert on this edge');
check('an insert marker shows on the wire', (await page.locator('.insmark').count()) === 1);
await page.mouse.up();
await page.waitForTimeout(400);
check('inserting splits the wire in two', (await page.locator('path.wire').count()) === wires + 1);

// ---- edge selection, reconnect handles, delete ----
await page.locator('path.wirehit').first().click({ force: true });
await page.waitForTimeout(250);
check('a wire selects', (await page.locator('path.wire.sel').count()) === 1);
check('both endpoints are draggable', (await page.locator('.endpoint').count()) === 2);
const edges = await page.locator('path.wire').count();
await page.locator('.cut').click();
await page.waitForTimeout(400);
check('the cut button removes it', (await page.locator('path.wire').count()) === edges - 1);

// ---- the furniture ----
for (const [sel, name] of [
  ['.menus .mbtn', 'menu bar'], ['.pfil .pf', 'palette chips'], ['.vt button', 'view toggle'],
  ['.ctrls button', 'zoom dock'], ['.mmap svg', 'minimap'], ['.bpill', 'build pill'],
  ['.toolbar.left input', 'palette search'], ['.toolbar select', 'provider selector'],
]) {
  check(`${name} is present`, (await page.locator(sel).count()) > 0);
}
const themeStatus = page.getByRole('button', { name: 'Theme: auto. Change theme' });
const saveStatus = page.getByRole('button', { name: 'Project saved. Save now (⌘S)' });
check('theme status is icon-only', (await themeStatus.innerText()).trim() === '◐');
check('save status is icon-only', (await saveStatus.innerText()).trim() === '💾');
await page.getByRole('button', { name: 'Help', exact: true }).click();
await page.getByRole('button', { name: 'Start tutorial' }).click();
check('Help can reopen the tutorial', (await page.getByRole('dialog').count()) === 1);
await page.getByRole('button', { name: 'Close tutorial' }).click();
const estimateStatus = page.locator('.topbar .chip[title^="Estimated maximum for one run"]');
check('the estimate names tokens and cost', /tokens · cost/.test(await estimateStatus.innerText()));
check('the toolbar omits the findings shortcut', !(await page.locator('.topbar').innerText()).includes('to fix'));
const closeGuide = page.getByRole('button', { name: 'Hide getting started guide' });
check('the getting-started guide has a close button', (await closeGuide.count()) === 1);
await closeGuide.click();
check('the close button hides the guide', (await page.locator('.guide').count()) === 0);
await page.getByRole('button', { name: 'show guide' }).click();
// Anchored inside the viewport, not below the fold.
const box = await page.locator('.ctrls').boundingBox();
check('the zoom dock is on screen', box.y + box.height <= 950, `bottom at ${Math.round(box.y + box.height)}`);

// ---- authoring surface (Phase K) ----
check('the dock holds three tabs',
  (await page.locator('.dtab').count()) === 3,
  (await page.locator('.dtab').allInnerTexts()).join(' | '));

// Six tabs in a 320px panel clipped the last to "Tes"; three moved to the dock.
const rtabs = await page.locator('.panel.right .tabs button').count();
const rclip = await page.evaluate(() => {
  const box = document.querySelector('.panel.right .tabs').getBoundingClientRect();
  return [...document.querySelectorAll('.panel.right .tabs button')]
    .filter((b) => b.getBoundingClientRect().right > box.right + 0.5).length;
});
check('no right-panel tab is clipped', rtabs === 4 && rclip === 0, `${rtabs} tabs, ${rclip} clipped`);

// The dock is inside the canvas column, not across the whole window.
const geo = await page.evaluate(() => {
  const r = (s) => { const e = document.querySelector(s); const b = e.getBoundingClientRect();
    return { l: b.left, r: b.right, t: b.top, b: b.bottom }; };
  return { canvas: r('.canvas'), dock: r('.dock'), mm: r('.mmap'), ctrls: r('.ctrls') };
});
check('the dock stays in the canvas column',
  geo.dock.l >= geo.canvas.l - 0.5 && geo.dock.r <= geo.canvas.r + 0.5);
check('the minimap and zoom dock clear it',
  geo.mm.b <= geo.dock.t + 1 && geo.ctrls.b <= geo.dock.t + 1);
check('the tip line is present', (await page.locator('.tip').count()) === 1);

// The guard dropped earlier reads on the node, not only in the inspector.
check('the guard reads on the node',
  (await page.locator('.node .lane .gc').count()) >= 1,
  (await page.locator('.node .lane .gc').allInnerTexts()).join(', '));

// Both toolbars are anchored to opposite edges and must never meet.
const bars = await page.evaluate(() => {
  const L = document.querySelector('.toolbar.left').getBoundingClientRect();
  const R = document.querySelector('.toolbar:not(.left)').getBoundingClientRect();
  return L.right - R.left;
});
check('the toolbars do not overlap', bars <= 0, `gap ${Math.round(-bars)}px`);

// An update loop shows up while the page sits still, not during a gesture: a
// ref callback rebuilt each render detaches and reattaches every measured
// element, and each swap is a state change. Idle here so that surfaces.
await page.waitForTimeout(6000);
check('no update loop while idle', errors.length === 0, errors.join(' | '));

// ---- responsive shell ----
// The console can embed Studio at tablet widths. The palette must remain a
// usable column, while the inspector floats over the canvas instead of taking
// the canvas's entire remaining width.
await page.setViewportSize({ width: 860, height: 760 });
await page.waitForTimeout(250);
const responsive = await page.evaluate(() => {
  const box = (selector) => {
    const element = document.querySelector(selector);
    const bounds = element.getBoundingClientRect();
    return { width: bounds.width, left: bounds.left, right: bounds.right };
  };
  const topbar = document.querySelector('.topbar');
  return {
    viewport: document.documentElement.clientWidth,
    documentScroll: document.documentElement.scrollWidth,
    topbarClient: topbar.clientWidth,
    topbarScroll: topbar.scrollWidth,
    palette: box('.panel.left'),
    canvas: box('.canvas'),
    inspector: box('.panel.right'),
  };
});
check('the narrow layout has no page-level horizontal overflow',
  responsive.documentScroll <= responsive.viewport + 1,
  `${responsive.documentScroll}px document in ${responsive.viewport}px viewport`);
check('the narrow toolbar wraps without horizontal overflow',
  responsive.topbarScroll <= responsive.topbarClient + 1,
  `${responsive.topbarScroll}px content in ${responsive.topbarClient}px toolbar`);
check('the narrow canvas keeps useful working space',
  responsive.canvas.width >= 600,
  `${Math.round(responsive.canvas.width)}px canvas beside ${Math.round(responsive.palette.width)}px palette`);
check('the narrow inspector overlays instead of squeezing the canvas',
  responsive.inspector.left >= responsive.canvas.left && responsive.inspector.right <= responsive.canvas.right + 1,
  `inspector ${Math.round(responsive.inspector.left)}-${Math.round(responsive.inspector.right)}, canvas ${Math.round(responsive.canvas.left)}-${Math.round(responsive.canvas.right)}`);

check('no page errors', errors.length === 0, errors.join(' | '));

await browser.close();
const failed = results.filter((r) => !r.pass);
console.log(`\n${results.length - failed.length}/${results.length} passed`);
process.exit(failed.length ? 1 : 0);
