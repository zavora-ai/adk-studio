/** The 14 action types and what each one configures.
 *
 *  Carried over from `adk-studio/ui/src/components/ActionPanels`, which spent
 *  8,729 lines across 14 bespoke React files. The *fields* were the value; the
 *  hand-written panel per type was not, and it let the types drift apart. This
 *  is the same surface declared once and rendered generically, so a field
 *  cannot exist in one panel's markup and nowhere in the schema.
 */

export type FieldKind = 'text' | 'number' | 'textarea' | 'select' | 'bool' | 'keyvalue';

export interface Field {
  key: string;
  label: string;
  kind: FieldKind;
  options?: string[];
  placeholder?: string;
  help?: string;
  /** Shown only when another field has one of these values. */
  when?: { field: string; is: string[] };
}

export interface ActionType {
  key: string;
  name: string;
  glyph: string;
  colorToken: string;
  /** One line, for the palette tile and the node body. */
  tag: string;
  fields: Field[];
}

/** Applies to every node, action or agent. Was `StandardPropertiesPanel`. */
export const COMMON_FIELDS: Field[] = [
  { key: 'description', label: 'Description', kind: 'text' },
  { key: 'output_key', label: 'Output key', kind: 'text', help: 'State key this node writes to.' },
  { key: 'input_mapping', label: 'Input mapping', kind: 'text', placeholder: 'state.field.path' },
  { key: 'skip_condition', label: 'Skip condition', kind: 'text', placeholder: 'state.flag === true' },
  { key: 'timeout', label: 'Timeout (s)', kind: 'number' },
  { key: 'retry_count', label: 'Retry count', kind: 'number' },
  { key: 'retry_delay', label: 'Retry delay (ms)', kind: 'number' },
  {
    key: 'error_mode', label: 'On error', kind: 'select',
    // These are adk_action's own ErrorHandling modes. The validator rejects
    // anything else at generate time, which is how an invented option was found.
    options: ['stop', 'continue', 'retry', 'fallback'],
    help: 'Stop ends the run; continue moves on; retry re-attempts; fallback substitutes a value.',
  },
  { key: 'fallback_value', label: 'Fallback value', kind: 'text', when: { field: 'error_mode', is: ['fallback'] } },
  { key: 'log_level', label: 'Log level', kind: 'select', options: ['none', 'error', 'info', 'debug'] },
  { key: 'enable_tracing', label: 'Emit traces', kind: 'bool' },
];

export const ACTION_TYPES: ActionType[] = [
  {
    key: 'trigger', name: 'Trigger', glyph: '\u{1F3AF}', colorToken: '--node-router',
    tag: 'webhook · cron · manual',
    fields: [
      { key: 'mode', label: 'Trigger type', kind: 'select', options: ['manual', 'webhook', 'schedule', 'event'] },
      { key: 'webhook_path', label: 'Webhook path', kind: 'text', placeholder: '/leads', when: { field: 'mode', is: ['webhook'] } },
      { key: 'http_method', label: 'HTTP method', kind: 'select', options: ['POST', 'GET', 'PUT'], when: { field: 'mode', is: ['webhook'] } },
      { key: 'auth_type', label: 'Auth', kind: 'select', options: ['none', 'api_key', 'bearer'], when: { field: 'mode', is: ['webhook'] } },
      { key: 'token_env', label: 'Token env var', kind: 'text', placeholder: 'WEBHOOK_TOKEN', when: { field: 'auth_type', is: ['bearer', 'api_key'] } },
      { key: 'cron', label: 'Cron expression', kind: 'text', placeholder: '0 9 * * 1-5', when: { field: 'mode', is: ['schedule'] } },
      { key: 'timezone', label: 'Timezone', kind: 'text', placeholder: 'UTC', when: { field: 'mode', is: ['schedule'] } },
      { key: 'event_type', label: 'Event type', kind: 'text', when: { field: 'mode', is: ['event'] } },
      { key: 'filter', label: 'Filter expression', kind: 'text', when: { field: 'mode', is: ['event'] } },
      { key: 'default_prompt', label: 'Default prompt', kind: 'textarea', when: { field: 'mode', is: ['manual'] } },
    ],
  },
  {
    key: 'http', name: 'HTTP', glyph: '\u{1F310}', colorToken: '--node-agent', tag: 'request',
    fields: [
      { key: 'method', label: 'HTTP method', kind: 'select', options: ['GET', 'POST', 'PUT', 'PATCH', 'DELETE'] },
      { key: 'url', label: 'URL', kind: 'text', placeholder: 'https://api.example.com/v1/{{id}}' },
      { key: 'headers', label: 'Headers', kind: 'keyvalue' },
      { key: 'auth_type', label: 'Auth type', kind: 'select', options: ['none', 'bearer', 'basic', 'api_key'] },
      { key: 'bearer_token', label: 'Bearer token', kind: 'text', placeholder: '{{TOKEN_VAR}}', when: { field: 'auth_type', is: ['bearer'] } },
      { key: 'username', label: 'Username', kind: 'text', when: { field: 'auth_type', is: ['basic'] } },
      { key: 'password', label: 'Password', kind: 'text', when: { field: 'auth_type', is: ['basic'] } },
      { key: 'api_key_name', label: 'API key header', kind: 'text', placeholder: 'X-API-Key', when: { field: 'auth_type', is: ['api_key'] } },
      { key: 'api_key_value', label: 'API key value', kind: 'text', placeholder: '{{API_KEY_VAR}}', when: { field: 'auth_type', is: ['api_key'] } },
      { key: 'body_type', label: 'Body type', kind: 'select', options: ['none', 'json', 'form', 'raw'] },
      { key: 'body', label: 'Body', kind: 'textarea', when: { field: 'body_type', is: ['json', 'form', 'raw'] } },
      { key: 'content_type', label: 'Content type', kind: 'text', placeholder: 'text/plain', when: { field: 'body_type', is: ['raw'] } },
      { key: 'response_type', label: 'Response type', kind: 'select', options: ['json', 'text', 'binary'] },
      { key: 'jsonpath', label: 'JSONPath extraction', kind: 'text', placeholder: '$.data.items[0].id' },
      { key: 'status_validation', label: 'Accept statuses', kind: 'text', placeholder: '200-299' },
      { key: 'rate_limit', label: 'Rate limit', kind: 'bool' },
      { key: 'rate_requests', label: 'Requests per window', kind: 'number', when: { field: 'rate_limit', is: ['true'] } },
      { key: 'rate_window', label: 'Window (s)', kind: 'number', when: { field: 'rate_limit', is: ['true'] } },
    ],
  },
  {
    key: 'database', name: 'Database', glyph: '\u{1F5C4}', colorToken: '--node-subgraph', tag: 'sql · nosql · kv',
    fields: [
      { key: 'provider', label: 'Database', kind: 'select', options: ['postgresql', 'mysql', 'sqlite', 'mongodb', 'redis'] },
      { key: 'connection', label: 'Connection string', kind: 'text', placeholder: '{{DATABASE_URL}}' },
      { key: 'credential_ref', label: 'Credential reference', kind: 'text', help: 'Prefer a vault reference over an inline secret.' },
      { key: 'operation', label: 'Operation', kind: 'select', options: ['query', 'insert', 'update', 'delete', 'get', 'set'] },
      { key: 'sql', label: 'SQL query', kind: 'textarea', when: { field: 'provider', is: ['postgresql', 'mysql', 'sqlite'] } },
      { key: 'params', label: 'Query parameters', kind: 'keyvalue', when: { field: 'provider', is: ['postgresql', 'mysql', 'sqlite'] } },
      { key: 'collection', label: 'Collection', kind: 'text', when: { field: 'provider', is: ['mongodb'] } },
      { key: 'filter', label: 'Filter', kind: 'textarea', when: { field: 'provider', is: ['mongodb'] } },
      { key: 'document', label: 'Document', kind: 'textarea', when: { field: 'provider', is: ['mongodb'] } },
      { key: 'redis_key', label: 'Key', kind: 'text', when: { field: 'provider', is: ['redis'] } },
      { key: 'redis_value', label: 'Value', kind: 'text', when: { field: 'provider', is: ['redis'] } },
      { key: 'ttl', label: 'TTL (s)', kind: 'number', when: { field: 'provider', is: ['redis'] } },
      { key: 'pool_size', label: 'Pool size', kind: 'number' },
    ],
  },
  {
    key: 'email', name: 'Email', glyph: '\u{1F4E7}', colorToken: '--node-loop', tag: 'send · read',
    fields: [
      { key: 'mode', label: 'Mode', kind: 'select', options: ['send', 'monitor'] },
      { key: 'host', label: 'Host', kind: 'text', placeholder: 'smtp.example.com' },
      { key: 'port', label: 'Port', kind: 'number' },
      { key: 'tls', label: 'SSL/TLS', kind: 'bool' },
      { key: 'username', label: 'Username', kind: 'text' },
      { key: 'password', label: 'Password', kind: 'text', placeholder: '{{SMTP_PASSWORD}}' },
      { key: 'from_email', label: 'From email', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'from_name', label: 'From name', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'to', label: 'To', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'cc', label: 'CC', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'bcc', label: 'BCC', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'subject', label: 'Subject', kind: 'text', when: { field: 'mode', is: ['send'] } },
      { key: 'body_type', label: 'Body type', kind: 'select', options: ['text', 'html'], when: { field: 'mode', is: ['send'] } },
      { key: 'body', label: 'Body', kind: 'textarea', when: { field: 'mode', is: ['send'] } },
      { key: 'folder', label: 'Folder', kind: 'text', placeholder: 'INBOX', when: { field: 'mode', is: ['monitor'] } },
      { key: 'unread_only', label: 'Unread only', kind: 'bool', when: { field: 'mode', is: ['monitor'] } },
      { key: 'mark_read', label: 'Mark as read', kind: 'bool', when: { field: 'mode', is: ['monitor'] } },
      { key: 'date_from', label: 'Date from', kind: 'text', when: { field: 'mode', is: ['monitor'] } },
      { key: 'date_to', label: 'Date to', kind: 'text', when: { field: 'mode', is: ['monitor'] } },
    ],
  },
  {
    key: 'file', name: 'File', glyph: '\u{1F4C1}', colorToken: '--node-sequential', tag: 'local · s3',
    fields: [
      { key: 'storage', label: 'Storage type', kind: 'select', options: ['local', 's3', 'gcs', 'azure'] },
      { key: 'operation', label: 'Operation', kind: 'select', // No `move`: it is a read then a write.
      options: ['read', 'write', 'list', 'delete'] },
      { key: 'path', label: 'Path or key', kind: 'text' },
      { key: 'bucket', label: 'Bucket', kind: 'text', when: { field: 'storage', is: ['s3', 'gcs', 'azure'] } },
      { key: 'region', label: 'Region', kind: 'text', when: { field: 'storage', is: ['s3'] } },
      { key: 'credentials', label: 'Credentials', kind: 'text', placeholder: '{{AWS_CREDENTIALS}}', when: { field: 'storage', is: ['s3', 'gcs', 'azure'] } },
      { key: 'presign', label: 'Generate presigned URL', kind: 'bool', when: { field: 'storage', is: ['s3'] } },
      { key: 'expiry', label: 'Expiry (s)', kind: 'number', when: { field: 'presign', is: ['true'] } },
      { key: 'format', label: 'File format', kind: 'select', options: ['raw', 'json', 'csv', 'xml'] },
      { key: 'encoding', label: 'Encoding', kind: 'text', placeholder: 'utf-8' },
      { key: 'append', label: 'Append mode', kind: 'bool', when: { field: 'operation', is: ['write'] } },
      { key: 'create_dirs', label: 'Create directories', kind: 'bool', when: { field: 'operation', is: ['write'] } },
      { key: 'content', label: 'Content', kind: 'textarea', when: { field: 'operation', is: ['write'] } },
      { key: 'recursive', label: 'Recursive', kind: 'bool', when: { field: 'operation', is: ['list'] } },
      { key: 'pattern', label: 'Pattern filter', kind: 'text', when: { field: 'operation', is: ['list'] } },
      { key: 'has_header', label: 'Has header row', kind: 'bool', when: { field: 'format', is: ['csv'] } },
      { key: 'delimiter', label: 'Delimiter', kind: 'text', when: { field: 'format', is: ['csv'] } },
      { key: 'quote', label: 'Quote character', kind: 'text', when: { field: 'format', is: ['csv'] } },
      { key: 'root_element', label: 'Root element', kind: 'text', when: { field: 'format', is: ['xml'] } },
    ],
  },
  {
    key: 'code', name: 'Code', glyph: '\u{1F4BB}', colorToken: '--accent-error', tag: 'rust · js · python',
    fields: [
      { key: 'language', label: 'Language', kind: 'select', // adk-action's CodeLanguage has no Python variant, whatever v2's panel offered.
      options: ['rust', 'javascript', 'typescript'] },
      { key: 'source', label: 'Source', kind: 'textarea' },
      { key: 'input_type', label: 'Input type', kind: 'select', options: ['state', 'json', 'text'] },
      { key: 'output_type', label: 'Output type', kind: 'select', options: ['state', 'json', 'text'] },
      { key: 'time_limit', label: 'Time limit (s)', kind: 'number' },
      { key: 'memory_limit', label: 'Memory limit (MB)', kind: 'number' },
      { key: 'network', label: 'Network access', kind: 'bool', help: 'Off unless the code genuinely needs it.' },
      { key: 'filesystem', label: 'File system access', kind: 'bool' },
    ],
  },
  {
    key: 'switch', name: 'Switch', glyph: '\u{1F500}', colorToken: '--node-router', tag: 'branch',
    fields: [
      { key: 'evaluation_mode', label: 'Evaluation', kind: 'select', options: ['first_match', 'all_match'] },
      { key: 'mode', label: 'Condition style', kind: 'select', options: ['field', 'expression'] },
      { key: 'field', label: 'Field', kind: 'text', placeholder: 'state.field.path', when: { field: 'mode', is: ['field'] } },
      { key: 'operator', label: 'Operator', kind: 'select', options: ['eq', 'ne', 'gt', 'lt', 'contains', 'matches'], when: { field: 'mode', is: ['field'] } },
      { key: 'value', label: 'Value to compare', kind: 'text', when: { field: 'mode', is: ['field'] } },
      { key: 'expression', label: 'JavaScript expression', kind: 'textarea', when: { field: 'mode', is: ['expression'] } },
      { key: 'output_port', label: 'Output port', kind: 'text', placeholder: 'branch_name' },
      { key: 'enable_default', label: 'Enable default branch', kind: 'bool' },
      { key: 'default_port', label: 'Default port name', kind: 'text', placeholder: 'default', when: { field: 'enable_default', is: ['true'] } },
    ],
  },
  {
    key: 'loop', name: 'Loop', glyph: '\u{1F504}', colorToken: '--node-loop', tag: 'iterate',
    fields: [
      { key: 'mode', label: 'Loop over', kind: 'select', options: ['for_each', 'times', 'while'] },
      { key: 'source', label: 'Source array', kind: 'text', placeholder: 'state.items', when: { field: 'mode', is: ['for_each'] } },
      { key: 'count', label: 'Iteration count', kind: 'number', when: { field: 'mode', is: ['times'] } },
      { key: 'count_expression', label: 'Count expression', kind: 'text', when: { field: 'mode', is: ['times'] } },
      { key: 'condition', label: 'Condition', kind: 'text', when: { field: 'mode', is: ['while'] } },
      { key: 'item_var', label: 'Item variable', kind: 'text', placeholder: 'item' },
      { key: 'index_var', label: 'Index variable', kind: 'text', placeholder: 'index' },
      { key: 'parallel', label: 'Run iterations in parallel', kind: 'bool', help: 'You are responsible for them being safe to run concurrently.' },
      { key: 'batch_size', label: 'Batch size', kind: 'number', when: { field: 'parallel', is: ['true'] } },
      { key: 'batch_delay', label: 'Delay between batches (ms)', kind: 'number', when: { field: 'parallel', is: ['true'] } },
      { key: 'collect', label: 'Collect results', kind: 'bool' },
      { key: 'aggregation_key', label: 'Aggregation key', kind: 'text', when: { field: 'collect', is: ['true'] } },
    ],
  },
  {
    key: 'merge', name: 'Merge', glyph: '\u{1F517}', colorToken: '--node-parallel', tag: 'fan-in',
    fields: [
      { key: 'strategy', label: 'Merge strategy', kind: 'select', options: ['all', 'any', 'first', 'concat'], help: 'The runtime supports several; pick the one the downstream node expects.' },
      { key: 'branch_keys', label: 'Branch keys', kind: 'text', placeholder: 'sales, archive' },
      { key: 'wait_count', label: 'Wait count', kind: 'number' },
      { key: 'enable_timeout', label: 'Enable timeout', kind: 'bool' },
      { key: 'timeout_duration', label: 'Timeout (s)', kind: 'number', when: { field: 'enable_timeout', is: ['true'] } },
      { key: 'timeout_behavior', label: 'On timeout', kind: 'select', options: ['proceed', 'fail'], when: { field: 'enable_timeout', is: ['true'] } },
    ],
  },
  {
    key: 'wait', name: 'Wait', glyph: '⏱', colorToken: '--text-muted', tag: 'delay · until',
    fields: [
      { key: 'mode', label: 'Wait for', kind: 'select', options: ['fixed', 'until', 'condition', 'webhook'] },
      { key: 'duration', label: 'Duration', kind: 'number', when: { field: 'mode', is: ['fixed'] } },
      { key: 'unit', label: 'Unit', kind: 'select', options: ['seconds', 'minutes', 'hours'], when: { field: 'mode', is: ['fixed'] } },
      { key: 'target_date', label: 'Target date/time', kind: 'text', when: { field: 'mode', is: ['until'] } },
      { key: 'timestamp_expression', label: 'Timestamp expression', kind: 'text', when: { field: 'mode', is: ['until'] } },
      { key: 'condition', label: 'Condition expression', kind: 'text', when: { field: 'mode', is: ['condition'] } },
      { key: 'poll_interval', label: 'Poll interval (s)', kind: 'number', when: { field: 'mode', is: ['condition'] } },
      { key: 'callback_path', label: 'Callback path', kind: 'text', when: { field: 'mode', is: ['webhook'] } },
      { key: 'max_wait', label: 'Maximum wait (s)', kind: 'number' },
    ],
  },
  {
    key: 'set', name: 'Set', glyph: '\u{1F4DD}', colorToken: '--node-sequential', tag: 'variables',
    fields: [
      { key: 'values', label: 'Values', kind: 'keyvalue' },
      { key: 'load_env', label: 'Load from .env', kind: 'bool' },
      { key: 'prefix_filter', label: 'Prefix filter', kind: 'text', when: { field: 'load_env', is: ['true'] } },
    ],
  },
  {
    key: 'transform', name: 'Transform', glyph: '⚙', colorToken: '--node-router', tag: 'map · reshape',
    fields: [
      { key: 'transform_type', label: 'Transform type', kind: 'select', options: ['jsonpath', 'template', 'builtin'] },
      { key: 'expression', label: 'Expression', kind: 'textarea', placeholder: 'items.map(i => i.id)' },
      { key: 'input_path', label: 'Input path', kind: 'text', placeholder: 'state.items' },
      { key: 'output_path', label: 'Output path', kind: 'text' },
    ],
  },
  {
    key: 'notification', name: 'Notification', glyph: '\u{1F514}', colorToken: '--node-subgraph', tag: 'slack · webhook',
    fields: [
      { key: 'channel', label: 'Channel', kind: 'select', options: ['slack', 'discord', 'teams', 'webhook'] },
      { key: 'webhook_url', label: 'Webhook URL', kind: 'text', placeholder: '{{SLACK_WEBHOOK_URL}}' },
      { key: 'target_channel', label: 'Target channel', kind: 'text', placeholder: '#sales' },
      { key: 'username', label: 'Username', kind: 'text' },
      { key: 'icon_url', label: 'Icon URL', kind: 'text' },
      { key: 'format', label: 'Format', kind: 'select', options: ['text', 'markdown', 'html'] },
      { key: 'message', label: 'Message text', kind: 'textarea' },
    ],
  },
  {
    key: 'rss', name: 'RSS', glyph: '\u{1F4E1}', colorToken: '--node-loop', tag: 'feed',
    fields: [
      { key: 'feed_url', label: 'Feed URL', kind: 'text' },
      { key: 'poll_interval', label: 'Poll interval (s)', kind: 'number' },
      { key: 'max_entries', label: 'Max entries', kind: 'number' },
      { key: 'include_content', label: 'Include full content', kind: 'bool' },
      { key: 'parse_media', label: 'Parse media/enclosures', kind: 'bool' },
      { key: 'keywords', label: 'Keywords', kind: 'text' },
      { key: 'categories', label: 'Categories/tags', kind: 'text' },
      { key: 'author', label: 'Author', kind: 'text' },
      { key: 'date_from', label: 'Date from', kind: 'text' },
      { key: 'date_to', label: 'Date to', kind: 'text' },
      { key: 'enable_tracking', label: 'Track seen items', kind: 'bool' },
      { key: 'state_key', label: 'State key', kind: 'text', when: { field: 'enable_tracking', is: ['true'] } },
      { key: 'max_tracked', label: 'Max tracked items', kind: 'number', when: { field: 'enable_tracking', is: ['true'] } },
    ],
  },
];

export const actionType = (key: string): ActionType | undefined =>
  ACTION_TYPES.find((a) => a.key === key);

/** Fields to show, given what is currently set. A `when` clause hides a field
 *  whose parent is not on the matching value. */
export function visibleFields(type: ActionType, config: Record<string, string>): Field[] {
  const shown = (f: Field) => {
    if (!f.when) return true;
    const parent = config[f.when.field] ?? '';
    return f.when.is.includes(parent);
  };
  return type.fields.filter(shown);
}
