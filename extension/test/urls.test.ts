import { describe, expect, it } from 'vitest';
import {
  apiUrl,
  browserUrl,
  canvasUrl,
  roomUrl,
  hostnameOf,
  isLoopbackHost,
  mergeAllowedHosts,
  originOf,
  projectCheckRoute,
} from '../src/core/urls';

describe('hosts', () => {
  it('recognises the names the server answers to by default', () => {
    for (const host of ['localhost', '127.0.0.1', '::1', '[::1]', 'studio.localhost', 'LOCALHOST']) {
      expect(isLoopbackHost(host), host).toBe(true);
    }
    for (const host of ['evil.example', '127.0.0.1.evil.example', 'name-54321.app.github.dev', '']) {
      expect(isLoopbackHost(host), host).toBe(false);
    }
  });

  it('extracts the host name without the port', () => {
    expect(hostnameOf('https://name-54321.app.github.dev/')).toBe('name-54321.app.github.dev');
    expect(hostnameOf('http://localhost:54321/')).toBe('localhost');
    expect(hostnameOf('http://[::1]:8788/')).toBe('::1');
    expect(hostnameOf('not a url')).toBeUndefined();
  });

  it('merges allowed hosts without duplicates and keeps what the user set', () => {
    expect(mergeAllowedHosts(undefined, [])).toBeUndefined();
    expect(mergeAllowedHosts('a.example, b.example', ['B.example', 'c.example'])).toBe(
      'a.example,b.example,c.example',
    );
    expect(mergeAllowedHosts('', ['x.dev'])).toBe('x.dev');
  });
});

describe('urls', () => {
  it('builds API URLs under the server root', () => {
    expect(apiUrl('http://localhost:54321/', 'workspace')).toBe('http://localhost:54321/api/v1/studio/workspace');
    expect(apiUrl('http://localhost:54321', '/workspace/events')).toBe(
      'http://localhost:54321/api/v1/studio/workspace/events',
    );
    expect(apiUrl('http://localhost:1/', projectCheckRoute('a/b c'))).toBe(
      'http://localhost:1/api/v1/studio/projects/a%2Fb%20c/check',
    );
  });

  it('builds the embedded canvas URL', () => {
    expect(canvasUrl('http://localhost:54321/', { projectId: 'p 1', theme: 'dark' })).toBe(
      'http://localhost:54321/?embed=vscode&project=p+1&theme=dark',
    );
  });

  it('keeps query parameters a tunnel added to the forwarded URL', () => {
    const url = new URL(canvasUrl('https://host.example/?tkn=abc', { projectId: 'p1', theme: 'light' }));
    expect(url.searchParams.get('tkn')).toBe('abc');
    expect(url.searchParams.get('embed')).toBe('vscode');
    expect(url.searchParams.get('project')).toBe('p1');
    expect(url.searchParams.get('theme')).toBe('light');
  });

  it('asks the canvas for compare mode only together with a project', () => {
    const url = new URL(canvasUrl('http://localhost:54321/', { projectId: 'p1', theme: 'dark', compare: 'HEAD' }));
    expect(url.searchParams.get('compare')).toBe('HEAD');
    expect(url.searchParams.get('embed')).toBe('vscode');
    expect(canvasUrl('http://localhost:54321/', { theme: 'dark', compare: 'HEAD' })).toBe('http://localhost:54321/?theme=dark');
  });

  it('opens the start screen without embed or project', () => {
    expect(canvasUrl('http://localhost:54321/', { theme: 'light' })).toBe('http://localhost:54321/?theme=light');
  });

  it('builds browser URLs and origins', () => {
    expect(browserUrl('http://localhost:54321/')).toBe('http://localhost:54321/');
    expect(browserUrl('http://localhost:54321/', 'p1')).toBe('http://localhost:54321/?project=p1');
    expect(originOf('http://localhost:54321/?embed=vscode')).toBe('http://localhost:54321');
    expect(originOf('https://name-54321.app.github.dev/')).toBe('https://name-54321.app.github.dev');
  });
});

describe('roomUrl', () => {
  it('opens the agent sidebar on a project, embedded, in the editor theme', () => {
    const url = new URL(roomUrl('http://localhost:54321/', { projectId: 'p 1', theme: 'dark' }));
    expect(url.searchParams.get('view')).toBe('room');
    expect(url.searchParams.get('embed')).toBe('vscode');
    expect(url.searchParams.get('project')).toBe('p 1');
    expect(url.searchParams.get('theme')).toBe('dark');
  });

  it('keeps what a forwarded address carries and leaves out what is not known', () => {
    const url = new URL(roomUrl('https://host.example/?tkn=abc', {}));
    expect(url.searchParams.get('tkn')).toBe('abc');
    expect(url.searchParams.has('project')).toBe(false);
    expect(url.searchParams.has('theme')).toBe(false);
  });
});
