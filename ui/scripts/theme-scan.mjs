#!/usr/bin/env node
/** Theme scan.
 *
 *  The classic unreadable-page bug is a colour whose only definition sits inside
 *  a media query or a `[data-theme]` block: in the un-stamped state — which is
 *  what most viewers get, since "system" stamps nothing — it never applies, and
 *  the page renders one theme's text on the other theme's ground.
 *
 *  Fails on:
 *    1. a component rule (not `:root`) declared inside a theme block
 *    2. a token used via var() that is never defined
 *    3. a token defined for light but missing from either dark block
 *    4. body without an explicit background token
 */
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const dir = new URL('../src/', import.meta.url).pathname;
const css = readdirSync(dir)
  .filter((f) => f.endsWith('.css'))
  .map((f) => readFileSync(join(dir, f), 'utf8'))
  .join('\n');

const problems = [];

/** Bodies of blocks whose selector matches, brace-counted so nesting is safe. */
function blocks(selectorRe) {
  const out = [];
  const re = new RegExp(selectorRe.source + '\\s*\\{', 'g');
  let m;
  while ((m = re.exec(css))) {
    let depth = 1;
    let i = m.index + m[0].length;
    const start = i;
    while (depth > 0 && i < css.length) {
      if (css[i] === '{') depth++;
      else if (css[i] === '}') depth--;
      i++;
    }
    out.push(css.slice(start, i - 1));
  }
  return out;
}

const themeBodies = [
  ...blocks(/@media \(prefers-color-scheme: dark\)/),
  ...blocks(/:root\[data-theme='dark'\]/),
];

// 1. Component rules inside a theme block.
for (const body of themeBodies) {
  const rule = body.match(/^\s*(?!--)[.#][\w-]+[^{}]*\{/m);
  if (rule) {
    problems.push(
      'a component rule sits inside a theme block: ' + rule[0].trim() +
      ' — style through tokens, or it never applies in the un-stamped state'
    );
  }
}

// 2. var() with no definition.
const defined = new Set([...css.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]));
for (const m of css.matchAll(/var\((--[\w-]+)/g)) {
  if (!defined.has(m[1])) problems.push('token ' + m[1] + ' is used but never defined');
}

// 3. Light tokens missing from a dark block.
const tokensIn = (body) => new Set([...body.matchAll(/(--[\w-]+)\s*:/g)].map((m) => m[1]));
const rootBodies = blocks(/(?<![\w\]]):root(?!\[|:)/);
const light = tokensIn(rootBodies[0] || '');
const darks = themeBodies.map(tokensIn);
// Layout values (a font stack, a measure) legitimately do not vary by theme.
const NOT_THEMED = new Set(['--mono']);
darks.forEach((dark, i) => {
  for (const t of light) {
    if (NOT_THEMED.has(t)) continue;
    if (!dark.has(t)) {
      problems.push('token ' + t + ' is defined for light but missing from dark block ' + (i + 1));
    }
  }
});
if (darks.length < 2) {
  problems.push(
    'expected two dark definitions: the media query for "system", and ' +
    '[data-theme="dark"] so an explicit choice wins in both directions'
  );
}

// 4. body must paint its own ground.
if (!/body\s*\{[^}]*background:\s*var\(/s.test(css)) {
  problems.push('body has no explicit background token, so it borrows the host ground');
}

if (problems.length) {
  console.error('theme scan failed:\n' + problems.map((p) => '  - ' + p).join('\n'));
  process.exit(1);
}
console.log('theme scan clean - ' + light.size + ' tokens, ' + darks.length + ' dark definitions');
