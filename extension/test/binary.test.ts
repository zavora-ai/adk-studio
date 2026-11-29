import { describe, expect, it } from 'vitest';
import {
  bundledBinaryPath,
  executableNames,
  expandConfiguredPath,
  findOnPath,
  resolveBinary,
  windowsExecutableExtensions,
  type BinaryLookup,
} from '../src/core/binary';

function lookup(files: string[], overrides: Partial<BinaryLookup> = {}): BinaryLookup {
  const set = new Set(files);
  return {
    extensionPath: '/ext',
    platform: 'linux',
    arch: 'x64',
    env: { PATH: '/usr/local/bin:/usr/bin' },
    homeDir: '/home/dev',
    isFile: (path) => set.has(path),
    ...overrides,
  };
}

describe('resolveBinary', () => {
  it('prefers the configured path over everything else', () => {
    const result = resolveBinary(
      lookup(['/opt/adk-studio', '/ext/bin/linux-x64/adk-studio', '/usr/bin/adk-studio'], {
        configuredPath: '/opt/adk-studio',
      }),
    );
    expect(result).toEqual({ ok: true, path: '/opt/adk-studio', source: 'setting' });
  });

  it('reports a configured path that does not exist instead of falling through', () => {
    const result = resolveBinary(lookup(['/usr/bin/adk-studio'], { configuredPath: '/nope/adk-studio' }));
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe('configured-missing');
      expect(result.message).toContain('/nope/adk-studio');
      expect(result.message).toContain('adkStudio.binaryPath');
    }
  });

  it('uses the bundled binary before PATH', () => {
    const result = resolveBinary(lookup(['/ext/bin/linux-x64/adk-studio', '/usr/bin/adk-studio']));
    expect(result).toEqual({ ok: true, path: '/ext/bin/linux-x64/adk-studio', source: 'bundled' });
  });

  it('searches PATH in order', () => {
    const result = resolveBinary(lookup(['/usr/bin/adk-studio', '/usr/local/bin/adk-studio']));
    expect(result).toEqual({ ok: true, path: '/usr/local/bin/adk-studio', source: 'path' });
  });

  it('falls back to the cargo bin folder when PATH lacks it', () => {
    const result = resolveBinary(lookup(['/home/dev/.cargo/bin/adk-studio']));
    expect(result).toEqual({ ok: true, path: '/home/dev/.cargo/bin/adk-studio', source: 'cargo' });
  });

  it('says how to install when nothing is found', () => {
    const result = resolveBinary(lookup([]));
    expect(result.ok).toBe(false);
    if (!result.ok) {
      expect(result.reason).toBe('not-found');
      expect(result.message).toContain('cargo install adk-studio');
      expect(result.tried).toEqual(['/ext/bin/linux-x64/adk-studio', 'PATH', '/home/dev/.cargo/bin/adk-studio']);
    }
  });

  it('treats a blank setting as unset', () => {
    const result = resolveBinary(lookup(['/usr/bin/adk-studio'], { configuredPath: '   ' }));
    expect(result).toMatchObject({ ok: true, source: 'path' });
  });

  it('resolves on Windows with .exe, PATHEXT and a case-insensitive Path variable', () => {
    const result = resolveBinary(
      lookup(['C:\\Tools\\adk-studio.exe'], {
        platform: 'win32',
        extensionPath: 'C:\\ext',
        homeDir: 'C:\\Users\\dev',
        env: { Path: '"C:\\Program Files\\Git\\cmd";C:\\Tools;', PATHEXT: '.COM;.EXE;.BAT;.CMD' },
      }),
    );
    expect(result).toEqual({ ok: true, path: 'C:\\Tools\\adk-studio.exe', source: 'path' });
  });

  it('finds the Windows bundled and cargo binaries with .exe', () => {
    expect(bundledBinaryPath('C:\\ext', 'win32', 'arm64')).toBe('C:\\ext\\bin\\win32-arm64\\adk-studio.exe');
    const result = resolveBinary(
      lookup(['C:\\Users\\dev\\.cargo\\bin\\adk-studio.exe'], {
        platform: 'win32',
        extensionPath: 'C:\\ext',
        homeDir: 'C:\\Users\\dev',
        env: {},
      }),
    );
    expect(result).toMatchObject({ ok: true, source: 'cargo' });
  });
});

describe('findOnPath', () => {
  it('skips empty and relative entries', () => {
    const found = findOnPath('adk-studio', {
      platform: 'linux',
      env: { PATH: ':bin:./x:/opt/bin' },
      isFile: (path) => path === '/opt/bin/adk-studio' || path === 'bin/adk-studio',
    });
    expect(found).toBe('/opt/bin/adk-studio');
  });

  it('returns undefined without PATH', () => {
    expect(findOnPath('rustc', { platform: 'darwin', env: {}, isFile: () => true })).toBeUndefined();
  });

  it('never resolves a .cmd or .bat shim, which cannot be spawned without a shell', () => {
    const found = findOnPath('adk-studio', {
      platform: 'win32',
      env: { PATH: 'C:\\npm', PATHEXT: '.CMD;.BAT' },
      isFile: (path) => path === 'C:\\npm\\adk-studio.cmd',
    });
    expect(found).toBeUndefined();
  });
});

describe('Windows names', () => {
  it('keeps only spawnable extensions and defaults to .exe', () => {
    expect(windowsExecutableExtensions('.COM;.EXE;.BAT;.CMD;.JS')).toEqual(['.com', '.exe']);
    expect(windowsExecutableExtensions(undefined)).toEqual(['.exe']);
    expect(windowsExecutableExtensions('.BAT')).toEqual(['.exe']);
  });

  it('does not append an extension twice', () => {
    expect(executableNames('adk-studio.EXE', 'win32', {})).toEqual(['adk-studio.EXE']);
    expect(executableNames('adk-studio', 'win32', {})).toEqual(['adk-studio.exe']);
    expect(executableNames('adk-studio', 'darwin', {})).toEqual(['adk-studio']);
  });
});

describe('expandConfiguredPath', () => {
  const base = { platform: 'linux' as const, homeDir: '/home/dev', workspaceRoot: '/work/app' };

  it('expands a leading tilde', () => {
    expect(expandConfiguredPath('~/bin/adk-studio', base)).toBe('/home/dev/bin/adk-studio');
  });

  it('expands ${workspaceFolder}', () => {
    expect(expandConfiguredPath('${workspaceFolder}/target/debug/adk-studio', base)).toBe(
      '/work/app/target/debug/adk-studio',
    );
  });

  it('resolves a relative path against the workspace', () => {
    expect(expandConfiguredPath('target/release/adk-studio', base)).toBe('/work/app/target/release/adk-studio');
  });

  it('handles Windows separators', () => {
    expect(
      expandConfiguredPath('~\\tools\\adk-studio.exe', { platform: 'win32', homeDir: 'C:\\Users\\dev' }),
    ).toBe('C:\\Users\\dev\\tools\\adk-studio.exe');
  });
});
