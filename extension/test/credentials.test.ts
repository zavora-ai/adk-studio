import { describe, expect, it } from 'vitest';
import { cleanCredentialNames, credentialNameProblem, credentialVariable } from '../src/core/credentials';

describe('tool server credential names', () => {
  it('reads a slot or a variable name as the variable', () => {
    expect(credentialVariable('github_token')).toBe('GITHUB_TOKEN');
    expect(credentialVariable('  Brave api-key ')).toBe('BRAVE_API_KEY');
  });

  it('accepts ordinary names and says why it refuses the rest', () => {
    expect(credentialNameProblem('github_token')).toBeUndefined();
    expect(credentialNameProblem('BRAVE_API_KEY')).toBeUndefined();
    expect(credentialNameProblem('')).toContain('GITHUB_TOKEN');
    expect(credentialNameProblem('2fa')).toContain('starting with a letter');
    expect(credentialNameProblem('a.b')).toContain('letters, digits');
    expect(credentialNameProblem('path')).toContain('used by the system');
    expect(credentialNameProblem('anthropic_api_key')).toContain('Set Provider Key');
    expect(credentialNameProblem('ADK_STUDIO_UI')).toContain("Studio's own settings");
  });

  it('cleans what was stored', () => {
    expect(cleanCredentialNames(['github_token', 'GITHUB_TOKEN', 'PATH', 7, 'b key'])).toEqual(['B_KEY', 'GITHUB_TOKEN']);
    expect(cleanCredentialNames(undefined)).toEqual([]);
    expect(cleanCredentialNames('GITHUB_TOKEN')).toEqual([]);
  });
});
