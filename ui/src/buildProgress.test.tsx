/** The modal exists to make a silent wait legible, so what it *says* is the
 *  thing worth testing. Rendered through react-dom/server: no DOM library, and
 *  it still exercises the real component. */

import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { BuildProgress } from './BuildProgress';
import type { PipelineBuildRecord } from './api';

const record = (over: Partial<PipelineBuildRecord> = {}): PipelineBuildRecord => ({
  id: 'b1',
  effective_pipeline: {
    emitter: 'native_rust',
    build_executor: 'enterprise',
    run_location: 'local',
    deployment_controller: 'none',
  },
  workspace_id: 'w1',
  snapshot_id: 's1',
  snapshot_checksum: 'abc',
  entrypoint_id: 'e1',
  status: 'building',
  evidence: null,
  output_artifact_id: null,
  external_verification: null,
  created_at: '2026-01-01T00:00:00Z',
  ...over,
});

const html = (props: Partial<Parameters<typeof BuildProgress>[0]> = {}) =>
  renderToStaticMarkup(
    <BuildProgress
      build={record()}
      starting={false}
      error={null}
      startedAt={Date.now()}
      onClose={() => {}}
      {...props}
    />,
  );

describe('BuildProgress', () => {
  it('says where the build is running', () => {
    // The whole production confusion was not knowing which task was doing what.
    expect(html()).toContain('the Enterprise builder');
    expect(html({ build: record({ effective_pipeline: {
      emitter: 'native_rust', build_executor: 'local',
      run_location: 'local', deployment_controller: 'none',
    } }) })).toContain('this server');
  });

  it('marks the stage it has reached', () => {
    const out = html();
    expect(out).toContain('Compiling');
    expect(out).toContain('class="now"');
  });

  it('shows each protocol check once the builder has run them', () => {
    const out = html({
      build: record({
        status: 'succeeded',
        evidence: {
          output: { checksum_sha256: 'd' },
          tests_passed: true,
          protocol_smoke: {
            handshake: true, entrypoint_discovery: true, scripted_turn: true,
            cancellation: false, shutdown: true,
          },
        },
      }),
    });
    for (const label of ['Handshake', 'Entrypoints', 'Scripted turn', 'Cancellation', 'Shutdown']) {
      expect(out).toContain(label);
    }
    // A failed check is distinguishable, not just present.
    expect(out).toContain('scheck no');
    expect(out).toContain('scheck ok');
  });

  it('keeps the failure visible with the stage that failed', () => {
    const out = html({ error: 'run_workspace_unwritable: could not write the run target to `/tmp/x`' });
    expect(out).toContain('Run blocked');
    expect(out).toContain('/tmp/x');
    expect(out).toContain('Close');
  });

  /// Measured: ~7.5s elapses before the build record exists, and the dialog
  /// showed "Queued" and nothing else for all of it.
  it('names the phase that runs before a build record exists', () => {
    const out = html({ build: null });
    expect(out).toContain('Snapshotting the project');
    expect(out).toContain('Locking the project revision');
    // And it must not claim a queue position it does not have yet.
    expect(out).not.toContain('the Enterprise builder');
  });

  /// A cached build arrives already succeeded, so nothing should still read as
  /// pending behind it.
  it('marks every earlier step done when the build is already succeeded', () => {
    const out = html({ build: record({ status: 'succeeded' }) });
    const done = out.match(/class="done"/g)?.length ?? 0;
    expect(done).toBeGreaterThanOrEqual(3);
  });

  /// External CI chooses its own signing key, so a build it registers is at
  /// best self-attested, and the dialog must not let it read as verified.
  it('says external evidence is self-attested and blocked, never verified', () => {
    const external = {
      emitter: 'native_rust', build_executor: 'external',
      run_location: 'external', deployment_controller: 'external',
    } as const;
    const attested = html({
      build: record({
        status: 'unverified',
        effective_pipeline: external,
        external_verification: { status: 'self_attested', signing_key_id: 'ci-key' },
      }),
    });
    expect(attested).toContain('your own CI');
    expect(attested).toContain('Self-attested');
    expect(attested).toContain('cannot be previewed, released or deployed');
    expect(attested).toContain('Run blocked');

    const failed = html({
      build: record({
        status: 'unverified',
        effective_pipeline: external,
        external_verification: {
          status: 'unverified', reasons: ['conformance_failed', 'signature_invalid'],
        },
      }),
    });
    expect(failed).toContain('conformance_failed, signature_invalid');
    expect(failed).not.toContain('Self-attested');
  });

  it('says it is starting once the build is done', () => {
    expect(html({ starting: true, build: record({ status: 'succeeded' }) }))
      .toContain('Starting the run');
  });
});
