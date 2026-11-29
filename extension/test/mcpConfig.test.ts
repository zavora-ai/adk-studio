import { describe, expect, it } from 'vitest';
import { mcpCommand, mcpConfigSnippet } from '../src/core/mcpConfig';

describe('mcpCommand', () => {
  it('runs the mcp subcommand over the folder', () => {
    expect(mcpCommand('/usr/bin/adk-studio', '/work/app')).toEqual({
      command: '/usr/bin/adk-studio',
      args: ['--dir', '/work/app', 'mcp'],
    });
  });
});

describe('mcpConfigSnippet', () => {
  it('produces the VS Code mcp.json shape', () => {
    const snippet = mcpConfigSnippet('vscode', '/usr/bin/adk-studio', [{ name: 'app', dir: '/work/app' }]);
    expect(JSON.parse(snippet)).toEqual({
      servers: {
        'adk-studio': { type: 'stdio', command: '/usr/bin/adk-studio', args: ['--dir', '/work/app', 'mcp'] },
      },
    });
    expect(snippet.endsWith('\n')).toBe(true);
  });

  it('produces the mcpServers shape', () => {
    const snippet = mcpConfigSnippet('mcpServers', 'adk-studio', [{ name: 'app', dir: '/work/app' }]);
    expect(JSON.parse(snippet)).toEqual({
      mcpServers: { 'adk-studio': { command: 'adk-studio', args: ['--dir', '/work/app', 'mcp'] } },
    });
  });

  it('escapes Windows paths as valid JSON', () => {
    const snippet = mcpConfigSnippet('mcpServers', 'C:\\Tools\\adk-studio.exe', [
      { name: 'My App', dir: 'C:\\Users\\dev\\My App' },
    ]);
    const parsed = JSON.parse(snippet) as { mcpServers: Record<string, { command: string; args: string[] }> };
    expect(parsed.mcpServers['adk-studio']?.command).toBe('C:\\Tools\\adk-studio.exe');
    expect(parsed.mcpServers['adk-studio']?.args[1]).toBe('C:\\Users\\dev\\My App');
  });

  it('gives each folder of a multi-root workspace its own unique entry', () => {
    const snippet = mcpConfigSnippet('vscode', 'adk-studio', [
      { name: 'Front End', dir: '/w/front' },
      { name: 'front-end', dir: '/w/front2' },
      { name: '???', dir: '/w/odd' },
    ]);
    expect(Object.keys((JSON.parse(snippet) as { servers: object }).servers)).toEqual([
      'adk-studio-front-end',
      'adk-studio-front-end-2',
      'adk-studio',
    ]);
  });
});
