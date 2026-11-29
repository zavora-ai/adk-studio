import { chromium } from 'playwright';

const OUT = process.argv[2];
const PROTO = process.argv[3];
const NEXT = process.argv[4];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 950 }, deviceScaleFactor: 2 });

// ---- the prototype ----
await page.goto('file://' + PROTO);
await page.waitForTimeout(600);
await page.screenshot({ path: `${OUT}/proto-start.png` });
// Its own start screen intercepts, so take the sample into the workflow plane.
const sample = page.locator('#s-sample');
if (await sample.count()) { await sample.click(); await page.waitForTimeout(600); }
await page.screenshot({ path: `${OUT}/proto-team.png` });
// Then drill into a member to reach the workflow plane.
const enter = page.locator('.enter').first();
if (await enter.count()) { await enter.click(); await page.waitForTimeout(600); }
await page.screenshot({ path: `${OUT}/proto-workflow.png` });
// ---- studio-next ----
await page.goto(NEXT);
await page.waitForTimeout(700);
await page.screenshot({ path: `${OUT}/next-start.png` });
// Answer the runtime question, then take the blank path.
const shape = page.locator('.path').nth(1);
if (await shape.count()) { await shape.click(); await page.waitForTimeout(300); }
const blank = page.locator('.path', { hasText: 'Blank team' });
if (await blank.count()) { await blank.click(); await page.waitForTimeout(900); }
await page.screenshot({ path: `${OUT}/next-workflow.png` });
const nextCrumb = page.locator('.crumbs button').first();
if (await nextCrumb.count()) { await nextCrumb.click(); await page.waitForTimeout(500); }
await page.screenshot({ path: `${OUT}/next-team.png` });

await browser.close();
console.log('captured');
