import { describe, expect, it } from 'vitest';
import { presentStudioError } from './friendlyError';

describe('presentStudioError', () => {
  it('turns a structured OpenAI binding failure into a vault action', () => {
    expect(presentStudioError('technical diagnostic', {
      code: 'run_binding_missing',
      binding_kind: 'credential',
      binding_key: 'openai_key',
      credential_name: 'OPENAI_API_KEY',
    })).toEqual({
      title: 'OpenAI credential required',
      message: 'Add OPENAI_API_KEY to the Credentials Vault, then run the project again.',
      action: {
        href: '/console/credentials',
        label: 'Open Credentials Vault',
      },
      technical: 'technical diagnostic',
    });
  });

  it('supports the legacy diagnostic while old servers roll out', () => {
    const technical = 'run_binding_missing: Credential binding `anthropic_key` needs workspace vault credential named `ANTHROPIC_API_KEY` or `anthropic_key`';
    const shown = presentStudioError(technical);
    expect(shown.title).toBe('Anthropic credential required');
    expect(shown.message).toContain('ANTHROPIC_API_KEY');
    expect(shown.action?.href).toBe('/console/credentials');
    expect(shown.technical).toBe(technical);
  });

  it('recognizes a configured credential whose stored value is unusable', () => {
    const shown = presentStudioError(
      'run_binding_missing: Credential binding `gemini_key` needs configured workspace vault value `GEMINI_API_KEY`',
    );
    expect(shown.title).toBe('Google Gemini credential required');
    expect(shown.action?.label).toBe('Open Credentials Vault');
  });

  it('does not send non-credential runtime bindings to the vault', () => {
    const shown = presentStudioError(
      'run_binding_missing: Service binding `database` needs Enterprise adapter for Service',
      { code: 'run_binding_missing', binding_key: 'database' },
    );
    expect(shown).toEqual({
      title: 'Runtime configuration required',
      message: 'Configure database before running this project.',
      technical: 'run_binding_missing: Service binding `database` needs Enterprise adapter for Service',
    });
  });

  it('turns a local worker permission race into a restart instruction', () => {
    const technical = 'pipeline_evidence_invalid: Permission denied (os error 13)';

    expect(presentStudioError(technical)).toEqual({
      title: 'Local build worker needs a restart',
      message: 'Studio was rebuilt while it was open. Restart Studio, then choose Build again.',
      technical,
    });
  });

  it('shows isolation and artifact refusals exactly as the server sent them', () => {
    const isolation = 'run_isolation_unavailable: isolated execution is not available on this host '
      + '(bubblewrap: Permission denied), so the generated target was not started. Install an OS sandbox '
      + '(bubblewrap on Linux), or for local development only set STUDIO_ALLOW_UNSANDBOXED_EXECUTION=true.';
    expect(presentStudioError(isolation, { code: 'run_isolation_unavailable' })).toEqual({ message: isolation });

    const wrapped = `pipeline_evidence_invalid: protocol smoke failed: ${isolation}`;
    expect(presentStudioError(wrapped)).toEqual({ message: wrapped });

    const mismatch = 'run_artifact_mismatch: build evidence lists no `bin/target` output';
    expect(presentStudioError(mismatch)).toEqual({ message: mismatch });
  });

  it('leaves unrelated errors unchanged', () => {
    expect(presentStudioError('project revision conflict')).toEqual({
      message: 'project revision conflict',
    });
  });
});
