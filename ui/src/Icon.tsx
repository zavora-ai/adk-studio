/** The icon set.
 *
 *  One 16-unit grid, one stroke weight, `currentColor` throughout, so an icon
 *  takes the colour of the text beside it and reads the same in both themes.
 *  These replace the emoji the node vocabulary was first drawn with: emoji
 *  render differently on every platform, ignore the theme, and cannot be
 *  tinted to say "disabled".
 *
 *  Every icon is decorative. The control it sits in carries the name, so the
 *  SVG is hidden from assistive technology.
 */

import type { ReactNode } from 'react';

const PATHS = {
  // ---- node kinds: agents ----
  agent: <><rect x="3" y="5.5" width="10" height="7.5" rx="2" /><path d="M8 3v2.5M6.2 9h.01M9.8 9h.01" /></>,
  code_agent: <><rect x="2.5" y="3.5" width="11" height="9" rx="2" /><path d="M6.5 6.5 5 8l1.5 1.5M9.5 6.5 11 8 9.5 9.5" /></>,
  sequential: <><path d="M2.5 8h10.5M10 5l3 3-3 3" /></>,
  parallel: <><path d="M3 4.5h10M3 8h10M3 11.5h10" /></>,
  loop: <><path d="M12.5 8a4.5 4.5 0 1 1-1.4-3.3" /><path d="M12.6 2.8v2.4h-2.4" /></>,
  conditional: <><path d="M2.5 8H6l2.5-3.5H13M6 8l2.5 3.5H13" /></>,
  router: <><circle cx="8" cy="8" r="5.5" /><path d="m10.2 5.8-1.4 3-3 1.4 1.4-3z" /></>,
  subgraph: <><rect x="2.5" y="2.5" width="11" height="11" rx="2" /><rect x="5.5" y="5.5" width="5" height="5" rx="1" /></>,
  remote: <><circle cx="8" cy="8" r="5.5" /><path d="M2.5 8h11M8 2.5c2.2 2.4 2.2 8.6 0 11M8 2.5c-2.2 2.4-2.2 8.6 0 11" /></>,
  workflow: <><rect x="2.5" y="3" width="11" height="10" rx="2" /><path d="M2.5 6.5h11M2.5 9.8h11" /></>,
  swarm: <><circle cx="4.5" cy="5" r="1.6" /><circle cx="11.5" cy="5" r="1.6" /><circle cx="8" cy="11" r="1.6" /></>,
  approval: <><path d="M8 2 13 4v4c0 3-2.1 5-5 6-2.9-1-5-3-5-6V4z" /><path d="m5.8 8 1.6 1.6 2.9-3.1" /></>,
  // ---- node kinds: actions ----
  trigger: <><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.6" /></>,
  http: <><circle cx="8" cy="8" r="5.5" /><path d="M2.5 8h11M8 2.5c2.2 2.4 2.2 8.6 0 11" /></>,
  set: <><path d="M3 4.5h10M3 8h6M3 11.5h8" /></>,
  transform: <><path d="M3 5h8.5M9 2.5 11.5 5 9 7.5M13 11H4.5M7 8.5 4.5 11 7 13.5" /></>,
  switch: <><path d="M2.5 5H6l4 6h3.5M2.5 11H6l1-1.5M9 6.5l1-1.5h3.5" /></>,
  merge: <><path d="M3 4h2.5L8 8l-2.5 4H3M8 8h5" /></>,
  wait: <><circle cx="8" cy="8" r="5.5" /><path d="M8 5v3l2 1.5" /></>,
  code: <><path d="M5.5 5 2.5 8l3 3M10.5 5l3 3-3 3M9 3.5l-2 9" /></>,
  database: <><ellipse cx="8" cy="4.5" rx="4.5" ry="2" /><path d="M3.5 4.5v7c0 1.1 2 2 4.5 2s4.5-.9 4.5-2v-7M3.5 8c0 1.1 2 2 4.5 2s4.5-.9 4.5-2" /></>,
  email: <><rect x="2.5" y="3.5" width="11" height="9" rx="1.5" /><path d="m3 5 5 4 5-4" /></>,
  notification: <><path d="M4.5 11V7.5a3.5 3.5 0 0 1 7 0V11l1 1.5h-9zM6.8 13.5a1.3 1.3 0 0 0 2.4 0" /></>,
  rss: <><path d="M3.5 12.5h.01M3.5 8.5a4 4 0 0 1 4 4M3.5 4.5a8 8 0 0 1 8 8" /></>,
  file: <><path d="M4.5 2.5h4.5l3 3v8h-7.5z" /><path d="M9 2.5v3h3" /></>,
  // ---- attachments ----
  guardrail: <><path d="M8 2 13 4v4c0 3-2.1 5-5 6-2.9-1-5-3-5-6V4z" /></>,
  memory: <><path d="M5.5 3.5h5a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-5a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2z" /><path d="M6.5 1.5v2M9.5 1.5v2M6.5 12.5v2M9.5 12.5v2M6.5 6.5h3v3h-3z" /></>,
  rag: <><path d="M3 3.5h4a1.5 1.5 0 0 1 1 .5 1.5 1.5 0 0 1 1-.5h4v8.5H9a1.5 1.5 0 0 0-1 .5 1.5 1.5 0 0 0-1-.5H3zM8 4v8.5" /></>,
  artifact: <><path d="m11.5 7-4 4a2.1 2.1 0 0 1-3-3l4.5-4.5a1.4 1.4 0 0 1 2 2L6.6 9.9" /></>,
  tool: <><path d="M10.5 2.5a3 3 0 0 0-2.7 4.2l-5 5 1.5 1.5 5-5a3 3 0 0 0 4-3.6l-1.9 1.9-1.6-.4-.4-1.6z" /></>,
  drawn_ui: <><path d="M3 12.5V9M6.5 12.5V4M10 12.5V7M13.5 12.5V5.5" /></>,
  // ---- actions ----
  search: <><circle cx="7" cy="7" r="4" /><path d="m10 10 3.5 3.5" /></>,
  arrange: <><rect x="2" y="6" width="3.5" height="4" rx="1" /><rect x="10.5" y="2.5" width="3.5" height="4" rx="1" /><rect x="10.5" y="9.5" width="3.5" height="4" rx="1" /><path d="M5.5 8H8M8 4.5v7M8 4.5h2.5M8 11.5h2.5" /></>,
  fit: <><path d="M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10" /></>,
  build: <><path d="m8.5 4.5 3 3M3 13l6-6M7 3l2-1 4 4-1 2z" /></>,
  run: <><path d="M5 3.5v9l7.5-4.5z" /></>,
  stop: <><rect x="4" y="4" width="8" height="8" rx="1.5" /></>,
  save: <><path d="M3 3h8l2 2v8H3z" /><path d="M5.5 3v3.5h4V3M5.5 13V9.5h5V13" /></>,
  deploy: <><path d="M8 10.5V2.5M5 5.5l3-3 3 3M3 10.5v2a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1v-2" /></>,
  plus: <><path d="M8 3.5v9M3.5 8h9" /></>,
  minus: <><path d="M3.5 8h9" /></>,
  close: <><path d="m4 4 8 8M12 4l-8 8" /></>,
  check: <><path d="m3.5 8.5 3 3 6-7" /></>,
  lock: <><rect x="3.5" y="7" width="9" height="6.5" rx="1.5" /><path d="M5.5 7V5a2.5 2.5 0 0 1 5 0v2" /></>,
  unlock: <><rect x="3.5" y="7" width="9" height="6.5" rx="1.5" /><path d="M5.5 7V5a2.5 2.5 0 0 1 4.8-1" /></>,
  list: <><path d="M5.5 4.5h8M5.5 8h8M5.5 11.5h8M2.5 4.5h.01M2.5 8h.01M2.5 11.5h.01" /></>,
  grid: <><rect x="2.5" y="2.5" width="4.5" height="4.5" rx="1" /><rect x="9" y="2.5" width="4.5" height="4.5" rx="1" /><rect x="2.5" y="9" width="4.5" height="4.5" rx="1" /><rect x="9" y="9" width="4.5" height="4.5" rx="1" /></>,
  // ---- theme ----
  theme_auto: <><circle cx="8" cy="8" r="5.5" /><path d="M8 2.5v11a5.5 5.5 0 0 0 0-11z" fill="currentColor" /></>,
  sun: <><circle cx="8" cy="8" r="2.8" /><path d="M8 1.5v1.7M8 12.8v1.7M1.5 8h1.7M12.8 8h1.7M3.4 3.4l1.2 1.2M11.4 11.4l1.2 1.2M12.6 3.4l-1.2 1.2M4.6 11.4l-1.2 1.2" /></>,
  moon: <><path d="M13 9.5A5.5 5.5 0 0 1 6.5 3a5.5 5.5 0 1 0 6.5 6.5z" /></>,
  // ---- menus ----
  new_file: <><path d="M4.5 2.5h4.5l3 3v8h-7.5z" /><path d="M9 2.5v3h3M8.2 8v3.5M6.5 9.8H10" /></>,
  folder: <><path d="M2.5 4.5h4l1.5 1.5h5.5v6.5h-11z" /></>,
  copy: <><rect x="5.5" y="5.5" width="8" height="8" rx="1.5" /><path d="M10.5 5.5v-2a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2" /></>,
  template: <><rect x="2.5" y="2.5" width="11" height="11" rx="2" /><path d="M2.5 6h11M6.5 6v7.5" /></>,
  settings: <><path d="M3 5h5M11 5h2M3 11h2M8 11h5" /><circle cx="9.5" cy="5" r="1.5" /><circle cx="6.5" cy="11" r="1.5" /></>,
  import: <><path d="M8 2.5v8M5 7.5l3 3 3-3M3 13.5h10" /></>,
  export: <><path d="M8 10.5v-8M5 5.5l3-3 3 3M3 13.5h10" /></>,
  undo: <><path d="M5.5 3 2.5 6l3 3" /><path d="M2.5 6h6.5a4 4 0 0 1 0 8H7" /></>,
  redo: <><path d="m10.5 3 3 3-3 3" /><path d="M13.5 6H7a4 4 0 0 0 0 8h2" /></>,
  trash: <><path d="M3 4.5h10M6.5 4.5v-2h3v2M4.5 4.5l.6 9h5.8l.6-9M6.8 7v4M9.2 7v4" /></>,
  select_all: <><rect x="2.5" y="2.5" width="11" height="11" rx="2" strokeDasharray="2 2" /><rect x="5.5" y="5.5" width="5" height="5" rx="1" /></>,
  minimap: <><rect x="2.5" y="3" width="11" height="10" rx="2" /><rect x="8.5" y="8" width="3.5" height="3.5" rx=".8" /></>,
  panel: <><rect x="2.5" y="3" width="11" height="10" rx="2" /><path d="M10 3v10" /></>,
  panelLeft: <><rect x="2.5" y="3" width="11" height="10" rx="2" /><path d="M6 3v10" /></>,
  diff: <><path d="M4.5 2.5v5M2 5h5M2 11.5h5M10.5 2.5v11M13.5 5.5l-3-3-3 3" /></>,
  eye: <><path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z" /><circle cx="8" cy="8" r="2" /></>,
  test: <><path d="M6.5 2.5v4L3 12.5a1 1 0 0 0 .9 1.5h8.2a1 1 0 0 0 .9-1.5L9.5 6.5v-4M5.5 2.5h5M5 10h6" /></>,
  preview: <><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="2" fill="currentColor" /></>,
  history: <><path d="M3 8a5 5 0 1 0 1.5-3.5L3 6M3 3v3h3M8 5.5V8l1.8 1.2" /></>,
  book: <><path d="M3.5 2.5h8a1 1 0 0 1 1 1v10h-8a1.5 1.5 0 0 1 0-3h8M3.5 12V4" /></>,
  tutorial: <><path d="m1.5 6 6.5-3 6.5 3L8 9zM4 7.5V11c1 1 2.5 1.5 4 1.5s3-.5 4-1.5V7.5" /></>,
  keyboard: <><rect x="1.5" y="4" width="13" height="8" rx="1.5" /><path d="M4 6.5h.01M6.5 6.5h.01M9 6.5h.01M11.5 6.5h.01M4.5 9.5h7" /></>,
  // ---- onboarding ----
  spark: <><path d="M8 2v3M8 11v3M2 8h3M11 8h3M4 4l2 2M10 10l2 2M12 4l-2 2M6 10l-2 2" /></>,
  link: <><path d="M6.5 9.5 9.5 6.5M7 4.5l1-1a2.5 2.5 0 0 1 3.5 3.5l-1 1M9 11.5l-1 1A2.5 2.5 0 0 1 4.5 9l1-1" /></>,
  bolt: <><path d="M9 1.5 3.5 9H8l-1 5.5L12.5 7H8z" /></>,
  flag: <><path d="M3.5 14V2.5M3.5 3h8l-1.5 3 1.5 3h-8" /></>,
} as const satisfies Record<string, ReactNode>;

export type IconName = keyof typeof PATHS;

interface Props {
  name: IconName;
  /** Rendered size in px. The grid is always 16 units. */
  size?: number;
}

export function Icon({ name, size = 14 }: Props) {
  return (
    <svg
      className="icon"
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {PATHS[name]}
    </svg>
  );
}

export const isIconName = (name: string): name is IconName => name in PATHS;
