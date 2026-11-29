/** URL and host helpers for talking to, and embedding, a Studio server. */

export type CanvasTheme = 'light' | 'dark';

export const API_PREFIX = 'api/v1/studio/';

/** Names the server answers to without `ADK_STUDIO_ALLOWED_HOSTS` (mirrors the binary). */
export function isLoopbackHost(hostname: string): boolean {
  const name = hostname.replace(/^\[|\]$/g, '').toLowerCase();
  return name === 'localhost' || name === '127.0.0.1' || name === '::1' || name.endsWith('.localhost');
}

/** Host name of a URL without port or IPv6 brackets; undefined when it is not a URL. */
export function hostnameOf(url: string): string | undefined {
  try {
    return new URL(url).hostname.replace(/^\[|\]$/g, '').toLowerCase();
  } catch {
    return undefined;
  }
}

/** `scheme://host[:port]` of a URL, for a Content-Security-Policy source. */
export function originOf(url: string): string {
  return new URL(url).origin;
}

/**
 * Value for `ADK_STUDIO_ALLOWED_HOSTS`: what the user already had in the
 * environment plus the hosts the editor forwards the port through.
 */
export function mergeAllowedHosts(existing: string | undefined, extra: Iterable<string>): string | undefined {
  const hosts: string[] = [];
  const add = (value: string): void => {
    const host = value.trim().toLowerCase();
    if (host !== '' && !hosts.includes(host)) {
      hosts.push(host);
    }
  };
  for (const entry of (existing ?? '').split(',')) {
    add(entry);
  }
  for (const entry of extra) {
    add(entry);
  }
  return hosts.length === 0 ? undefined : hosts.join(',');
}

function withSlash(base: string): string {
  return base.endsWith('/') ? base : `${base}/`;
}

/** Absolute URL of an API route such as `workspace` or `projects/<id>/check`. */
export function apiUrl(serverUrl: string, route: string): string {
  return new URL(API_PREFIX + route.replace(/^\/+/, ''), withSlash(serverUrl)).toString();
}

export function projectCheckRoute(projectId: string): string {
  return `projects/${encodeURIComponent(projectId)}/check`;
}

export interface CanvasUrlOptions {
  /** Open this project's canvas directly, embedded, with no start screen. */
  projectId?: string;
  theme?: CanvasTheme;
  /** Open the project in compare mode against this git revision (`HEAD`). */
  compare?: string;
}

/**
 * URL the webview frames. With a project it is the embedded canvas; without
 * one it is Studio's own start screen. Query parameters the forwarded URL
 * already carries (some tunnels add a token) are kept.
 */
export function canvasUrl(externalUrl: string, options: CanvasUrlOptions): string {
  const url = new URL(externalUrl);
  if (options.projectId !== undefined) {
    url.searchParams.set('embed', 'vscode');
    url.searchParams.set('project', options.projectId);
    if (options.compare !== undefined) {
      url.searchParams.set('compare', options.compare);
    }
  }
  if (options.theme !== undefined) {
    url.searchParams.set('theme', options.theme);
  }
  return url.toString();
}

/** URL of the agent sidebar ("the room") for the editor's side bar: the
 *  same page as `?view=room` in a browser, told it is embedded. */
export function roomUrl(externalUrl: string, options: { projectId?: string; theme?: CanvasTheme }): string {
  const url = new URL(externalUrl);
  url.searchParams.set('view', 'room');
  url.searchParams.set('embed', 'vscode');
  if (options.projectId !== undefined) {
    url.searchParams.set('project', options.projectId);
  }
  if (options.theme !== undefined) {
    url.searchParams.set('theme', options.theme);
  }
  return url.toString();
}

/** URL for the system browser: the full Studio UI, optionally on one project. */
export function browserUrl(externalUrl: string, projectId?: string): string {
  const url = new URL(externalUrl);
  if (projectId !== undefined) {
    url.searchParams.set('project', projectId);
  }
  return url.toString();
}
