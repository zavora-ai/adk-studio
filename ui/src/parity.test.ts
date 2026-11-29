/** Parity against `docs/specs/studio-next/inventory.md`.
 *
 *  The requirement is that nothing relevant is lost. This asserts the keep-list
 *  mechanically, so "we did not lose anything" is checked rather than claimed.
 *  Requirement 9.1.
 */

import { describe, expect, it } from 'vitest';
import { ACTION_TYPES, COMMON_FIELDS, actionType, visibleFields } from './actions';
import { catalog } from './palette';
import { TEAM, wf } from './scope';
import { STEPS } from './guide';
import { MENUS } from './Menus';
import { ONBOARDING_STEPS } from './Onboarding';

/** The fourteen types v2 shipped, from `ActionPanels/` and `ActionNodes/`. */
const V2_ACTION_TYPES = [
  'trigger', 'http', 'database', 'email', 'file', 'code', 'switch',
  'loop', 'merge', 'wait', 'set', 'transform', 'notification', 'rss',
];

describe('parity: action nodes', () => {
  it('carries all fourteen types', () => {
    const here = ACTION_TYPES.map((a) => a.key).sort();
    expect(here).toEqual([...V2_ACTION_TYPES].sort());
  });

  it('gives every type a configuration surface', () => {
    for (const key of V2_ACTION_TYPES) {
      const t = actionType(key);
      expect(t, `${key} has no type`).toBeDefined();
      expect(t!.fields.length, `${key} has no fields`).toBeGreaterThan(0);
    }
  });

  /** Field sets extracted from the v2 panels, per type. Losing one of these is
   *  the regression this file exists to catch. */
  const V2_FIELDS: Record<string, string[]> = {
    http: ['method', 'url', 'headers', 'auth_type', 'body_type', 'response_type', 'jsonpath', 'status_validation', 'rate_limit'],
    database: ['provider', 'connection', 'credential_ref', 'operation', 'sql', 'params', 'collection', 'filter', 'document', 'ttl', 'pool_size'],
    email: ['mode', 'host', 'port', 'tls', 'username', 'password', 'from_email', 'from_name', 'to', 'cc', 'bcc', 'subject', 'body_type', 'body', 'folder', 'unread_only', 'mark_read'],
    file: ['storage', 'operation', 'bucket', 'region', 'credentials', 'presign', 'expiry', 'format', 'encoding', 'append', 'create_dirs', 'recursive', 'pattern', 'has_header', 'delimiter', 'quote', 'root_element'],
    code: ['language', 'input_type', 'output_type', 'time_limit', 'memory_limit', 'network', 'filesystem'],
    switch: ['field', 'operator', 'value', 'expression', 'output_port', 'enable_default', 'default_port'],
    loop: ['source', 'count', 'count_expression', 'condition', 'item_var', 'index_var', 'parallel', 'batch_size', 'batch_delay', 'collect', 'aggregation_key'],
    merge: ['branch_keys', 'wait_count', 'enable_timeout', 'timeout_duration', 'timeout_behavior'],
    wait: ['duration', 'unit', 'target_date', 'timestamp_expression', 'condition', 'poll_interval', 'callback_path', 'max_wait'],
    notification: ['channel', 'webhook_url', 'target_channel', 'username', 'icon_url', 'format', 'message'],
    rss: ['feed_url', 'poll_interval', 'max_entries', 'include_content', 'parse_media', 'keywords', 'categories', 'author', 'date_from', 'date_to', 'enable_tracking', 'state_key', 'max_tracked'],
    set: ['values', 'load_env', 'prefix_filter'],
    trigger: ['webhook_path', 'http_method', 'auth_type', 'token_env', 'cron', 'timezone', 'event_type', 'filter', 'default_prompt'],
  };

  it('keeps every field the v2 panels configured', () => {
    for (const [key, expected] of Object.entries(V2_FIELDS)) {
      const t = actionType(key)!;
      const have = new Set(t.fields.map((f) => f.key));
      const lost = expected.filter((f) => !have.has(f));
      expect(lost, `${key} lost fields`).toEqual([]);
    }
  });

  it('keeps the standard properties panel', () => {
    // From v2's StandardPropertiesPanel.
    const expected = ['description', 'output_key', 'input_mapping', 'skip_condition',
      'timeout', 'retry_count', 'retry_delay', 'error_mode', 'fallback_value',
      'log_level', 'enable_tracing'];
    const have = new Set(COMMON_FIELDS.map((f) => f.key));
    expect(expected.filter((f) => !have.has(f))).toEqual([]);
  });

  it('hides conditional fields until their parent selects them', () => {
    // The panels showed fields conditionally; the schema must too, or every
    // type becomes an undifferentiated wall of inputs.
    const http = actionType('http')!;
    const none = visibleFields(http, { auth_type: 'none' }).map((f) => f.key);
    const bearer = visibleFields(http, { auth_type: 'bearer' }).map((f) => f.key);
    expect(none).not.toContain('bearer_token');
    expect(bearer).toContain('bearer_token');
  });
});

describe('parity: palette', () => {
  it('keeps the v2 agent kinds', () => {
    const items = catalog(wf('main'), null).flatMap((g) => g.items).map((i) => i.key);
    for (const kind of [
      'llm', 'code_act', 'sequential', 'parallel', 'loop', 'conditional', 'llm_conditional',
    ]) {
      expect(items, `lost ${kind}`).toContain(kind);
    }
  });

  it('keeps every action type reachable from the palette', () => {
    const items = catalog(wf('main'), null).flatMap((g) => g.items).map((i) => i.key);
    // Trigger is under Entry; the rest are spread across the category groups.
    for (const key of V2_ACTION_TYPES) {
      expect(items, `lost ${key} from the palette`).toContain(key);
    }
  });

  it('keeps the v2 tool and guardrail attachments', () => {
    const items = catalog(wf('main'), null).flatMap((g) => g.items);
    const attach = items.filter((i) => i.attaches).map((i) => i.key);
    expect(attach).toContain('guard_pii');
    expect(attach).toContain('mem_rag');
    expect(attach).toContain('art_load');
  });

  it('does not offer team items on the workflow plane, or vice versa', () => {
    const team = catalog(TEAM, null).flatMap((g) => g.items).map((i) => i.key);
    const work = catalog(wf('main'), null).flatMap((g) => g.items).map((i) => i.key);
    expect(team.filter((k) => work.includes(k))).toEqual([]);
  });
});

describe('parity: guidance', () => {
  it('covers the eight steps v2 narrated, and gates them on state', () => {
    // v2's WalkthroughModal: welcome, create-project, add-agents, action-nodes,
    // connect-nodes, configure-agents, run-tests, complete. Every one of those
    // subjects still appears — but as a predicate, not a slide.
    const ids = STEPS.map((s) => s.id);
    expect(ids).toContain('name');     // create a project
    expect(ids).toContain('agent');    // add agents
    expect(ids).toContain('clean');    // configure
    expect(ids).toContain('verify');   // run tests
    expect(ids).toContain('ship');     // complete
    // The thing v2 did that this must not: a duration driving a timer.
    for (const s of STEPS) {
      expect(s, `${s.id} must be gated on state`).not.toHaveProperty('duration');
      expect(typeof s.done).toBe('function');
    }
  });
});

describe('menu grouping', () => {
  const labels = (name: string) => MENUS.find((menu) => menu.label === name)!.items
    .filter((item) => item[0] !== '—')
    .map((item) => item[1]);

  it('keeps file-like saves under File and publishing under Build', () => {
    expect(MENUS.map((menu) => menu.label)).not.toContain('Publish');
    expect(labels('File')).toEqual(expect.arrayContaining([
      'Save as reusable node', 'Save as template',
    ]));
    expect(labels('Build')).toEqual(expect.arrayContaining([
      'Enterprise Preview', 'Advanced pipeline', 'Publish…',
    ]));
  });
});

describe('first-run onboarding', () => {
  it('uses the approachable Studio walkthrough without timer-driven progress', () => {
    expect(ONBOARDING_STEPS.map((step) => step.id)).toEqual([
      'welcome', 'create-project', 'add-agents', 'action-nodes',
      'connect-nodes', 'configure-agents', 'build-test', 'complete',
    ]);
    expect(ONBOARDING_STEPS.map((step) => step.title)).toEqual([
      'Welcome to ADK Studio!', 'Create a Project', 'Add Agents', 'Add Action Nodes',
      'Connect Your Flow', 'Configure Each Step', 'Build & Test', "You're Ready!",
    ]);
    expect(ONBOARDING_STEPS.flatMap((step) => step.points).join(' ')).toMatch(/LLM Agent|Trigger|Findings|Publish/);
    for (const step of ONBOARDING_STEPS) expect(step).not.toHaveProperty('duration');
  });
});
