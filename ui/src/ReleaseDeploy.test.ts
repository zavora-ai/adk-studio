import { describe, expect, it } from 'vitest';
import type { StudioDeploymentRecord } from './api';
import { activeDeployment, invokeCommand, nextVersion } from './ReleaseDeploy';

function deployment(overrides: Partial<StudioDeploymentRecord>): StudioDeploymentRecord {
  return {
    id: 'd1', agent_id: 'a', agent_version_id: 'v', release_id: 'r', build_id: 'b',
    environment_id: 'e', deployment_revision: 1, previous_deployment_id: null,
    promotion_source_deployment_id: null, rollback_of_deployment_id: null,
    status: 'healthy', active: true, failure: null, runtime_session_id: 'run-1',
    deployed_at: '2026-11-30T10:00:00Z',
    binding_set: { activations: [{ id: 'act-1', kind: 'manual', content_mapping: { text: 'text' }, deduplication_key: null, callback_url: null }] },
    ...overrides,
  };
}

describe('release and deploy', () => {
  it('suggests a version past every published one', () => {
    expect(nextVersion([])).toBe('0.1.0');
    expect(nextVersion(['0.1.0'])).toBe('0.1.1');
    expect(nextVersion(['0.1.9', '0.2.0', '0.1.10'])).toBe('0.2.1');
    expect(nextVersion(['1.0.0', 'not-a-version'])).toBe('1.0.1');
  });

  it('opens on the newest active, healthy deployment', () => {
    const older = deployment({ id: 'old', deployed_at: '2026-11-30T09:00:00Z' });
    const newer = deployment({ id: 'new', deployed_at: '2026-11-30T11:00:00Z' });
    const replaced = deployment({ id: 'replaced', active: false, deployed_at: '2026-11-30T12:00:00Z' });
    const failed = deployment({ id: 'failed', status: 'failed', active: false });
    expect(activeDeployment([older, replaced, newer, failed])?.id).toBe('new');
    expect(activeDeployment([replaced, failed])).toBeNull();
  });

  it('gives a command that reaches the deployment', () => {
    const command = invokeCommand('http://localhost:8788', deployment({}));
    expect(command).toContain('http://localhost:8788/api/v1/studio/deployments/d1/activations/act-1/invoke');
    expect(command).toContain('"content":{"text":"Hello"}');
    expect(invokeCommand('http://localhost:8788', deployment({ binding_set: { activations: [] } }))).toBeNull();
  });
});
