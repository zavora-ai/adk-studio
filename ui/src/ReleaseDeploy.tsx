import { useEffect, useMemo, useState } from 'react';
import {
  ApiError,
  canonicalApi,
  type EnterpriseEnvironment,
  type PipelineBuildRecord,
  type StudioDeploymentRecord,
  type StudioReleaseRecord,
} from './api';

interface Props {
  projectId: string;
  projectName: string;
  busy: boolean;
  onBusy: (busy: boolean) => void;
  onComplete: (message: string) => void;
  onError: (message: string) => void;
  onClose: () => void;
}

export function ReleaseDeploy({
  projectId,
  projectName,
  busy,
  onBusy,
  onComplete,
  onError,
  onClose,
}: Props) {
  const [builds, setBuilds] = useState<PipelineBuildRecord[]>([]);
  const [releases, setReleases] = useState<StudioReleaseRecord[]>([]);
  const [environments, setEnvironments] = useState<EnterpriseEnvironment[]>([]);
  const [buildId, setBuildId] = useState('');
  const [releaseId, setReleaseId] = useState('');
  const [environmentId, setEnvironmentId] = useState('');
  const [version, setVersion] = useState('0.1.0');
  const [result, setResult] = useState<StudioDeploymentRecord | null>(null);
  const [promotionEnvironmentId, setPromotionEnvironmentId] = useState('');

  const selectedBuild = useMemo(
    () => builds.find((build) => build.id === buildId) ?? null,
    [buildId, builds],
  );
  const selectedRelease = useMemo(
    () => releases.find((release) => release.id === releaseId) ?? null,
    [releaseId, releases],
  );

  const load = async () => {
    const [candidateBuilds, published, envs] = await Promise.all([
      canonicalApi.previewCandidates(projectId),
      canonicalApi.releases(projectId),
      canonicalApi.environments(),
    ]);
    const persisted = candidateBuilds.filter((build) => Boolean(build.output_artifact_id));
    setBuilds(persisted);
    setReleases(published);
    setEnvironments(envs.filter((environment) => environment.status === 'active'));
    setBuildId((current) => current || persisted[0]?.id || '');
    setReleaseId((current) => current || published[0]?.id || '');
    setEnvironmentId((current) => current || envs.find((environment) => environment.status === 'active')?.id || '');
  };

  useEffect(() => {
    void load().catch((error) => onError(error instanceof Error ? error.message : String(error)));
  }, [projectId]);

  const publish = async () => {
    if (!selectedBuild) return;
    onBusy(true);
    try {
      const release = await canonicalApi.publishRelease(projectId, {
        snapshot_id: selectedBuild.snapshot_id,
        build_id: selectedBuild.id,
        version,
        name: `${projectName} ${version}`,
        warnings: [],
        acknowledgements: [],
      });
      await load();
      setReleaseId(release.id);
      onComplete(`Release ${release.version} published without regenerating its snapshot or artifact.`);
    } catch (error) {
      onError(error instanceof ApiError ? error.message : String(error));
    } finally {
      onBusy(false);
    }
  };

  const deploy = async () => {
    if (!selectedRelease || !environmentId) return;
    const releaseBuild = builds.find((build) =>
      selectedRelease.compatible_build_ids.includes(build.id),
    );
    if (!releaseBuild) {
      onError('No persisted compatible build is available for this release.');
      return;
    }
    const request = {
      release_id: selectedRelease.id,
      build_id: releaseBuild.id,
      entrypoint_id: releaseBuild.entrypoint_id,
      environment_id: environmentId,
      policy: { health_timeout_seconds: 30, max_restarts: 3 },
      activations: [{
        id: crypto.randomUUID(), kind: 'manual' as const, content_mapping: { text: 'text' },
        deduplication_key: null, callback_url: null,
      }],
    };
    onBusy(true);
    try {
      await canonicalApi.validateDeployment(request);
      const deployment = await canonicalApi.deploy(request);
      setResult(deployment);
      onComplete(
        deployment.status === 'healthy'
          ? `Deployment ${deployment.id} is healthy and active.`
          : `Deployment ${deployment.id} failed its health gate; the previous deployment remains active.`,
      );
    } catch (error) {
      onError(error instanceof ApiError ? error.message : String(error));
    } finally {
      onBusy(false);
    }
  };

  const promote = async () => {
    if (!result || !promotionEnvironmentId) return;
    onBusy(true);
    try {
      const promoted = await canonicalApi.promoteDeployment(result.id, promotionEnvironmentId);
      setResult(promoted);
      onComplete(`Deployment ${promoted.id} was revalidated and promoted after its health gate.`);
    } catch (error) {
      onError(error instanceof ApiError ? error.message : String(error));
    } finally {
      onBusy(false);
    }
  };

  const rollback = async () => {
    if (!result) return;
    onBusy(true);
    try {
      const rolledBack = await canonicalApi.rollbackDeployment(result.id);
      setResult(rolledBack);
      onComplete(`Rollback revision ${rolledBack.deployment_revision} is healthy and active.`);
    } catch (error) {
      onError(error instanceof ApiError ? error.message : String(error));
    } finally {
      onBusy(false);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" role="dialog" aria-modal="true" aria-label="Release and deploy"
        onClick={(event) => event.stopPropagation()}>
        <div className="modal-head">
          <div>
            <h3>Release and deploy</h3>
            <p className="hint">Publish proven content, then activate it only after the target is healthy.</p>
          </div>
          <button className="btn" onClick={onClose}>Close</button>
        </div>
        <div className="modal-body">
          <div className="dest">
            <div className="dest-head"><b>1. Immutable release</b></div>
            {builds.length === 0 ? (
              <p className="hint warn">Run or Preview a successful persisted build first.</p>
            ) : (
              <>
                <label>Verified build
                  <select value={buildId} onChange={(event) => setBuildId(event.target.value)}>
                    {builds.map((build) => (
                      <option key={build.id} value={build.id}>
                        {build.snapshot_checksum.slice(0, 12)} · {build.id.slice(0, 8)}
                      </option>
                    ))}
                  </select>
                </label>
                <label>Semantic version
                  <input value={version} onChange={(event) => setVersion(event.target.value)}
                    placeholder="1.0.0" />
                </label>
                <button className="btn primary" disabled={busy || !buildId || !version.trim()}
                  onClick={() => void publish()}>Publish release</button>
              </>
            )}
          </div>
          <div className="dest">
            <div className="dest-head"><b>2. Health-gated deployment</b></div>
            {releases.length === 0 ? (
              <p className="hint">Publish a release to enable deployment.</p>
            ) : (
              <>
                <label>Release
                  <select value={releaseId} onChange={(event) => setReleaseId(event.target.value)}>
                    {releases.map((release) => (
                      <option key={release.id} value={release.id}>
                        {release.version} · {release.snapshot_checksum.slice(0, 12)}
                      </option>
                    ))}
                  </select>
                </label>
                <label>Environment
                  <select value={environmentId} onChange={(event) => setEnvironmentId(event.target.value)}>
                    {environments.map((environment) => (
                      <option key={environment.id} value={environment.id}>{environment.name}</option>
                    ))}
                  </select>
                </label>
                <button className="btn primary" disabled={busy || !releaseId || !environmentId}
                  onClick={() => void deploy()}>Validate and deploy</button>
              </>
            )}
          </div>
          {result && (
            <div className={`dest${result.status === 'failed' ? ' blocked' : ''}`}>
              <div className="dest-head">
                <b>{result.status === 'healthy' ? 'Healthy and active' : 'Health gate failed'}</b>
                <span className={`chip ${result.status === 'healthy' ? 'ok' : 'warn'}`}>
                  {result.status}
                </span>
              </div>
              <p className="hint">Registry {result.agent_id}</p>
              <p className="hint">Version {result.agent_version_id}</p>
              <p className="hint">Deployment {result.id} · revision {result.deployment_revision}</p>
              {result.failure && <p className="hint warn">{result.failure}</p>}
              {result.status === 'healthy' && (
                <>
                  <label>Promotion destination
                    <select value={promotionEnvironmentId} onChange={(event) => setPromotionEnvironmentId(event.target.value)}>
                      <option value="">Select a later environment</option>
                      {environments.filter((environment) => environment.id !== result.environment_id).map((environment) => (
                        <option key={environment.id} value={environment.id}>{environment.name}</option>
                      ))}
                    </select>
                  </label>
                  <div className="row">
                    <button className="btn" disabled={busy || !promotionEnvironmentId}
                      onClick={() => void promote()}>Promote</button>
                    <button className="btn" disabled={busy || !result.previous_deployment_id}
                      onClick={() => void rollback()}>Rollback</button>
                  </div>
                </>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
