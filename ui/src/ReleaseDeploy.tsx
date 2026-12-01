import { useEffect, useMemo, useState } from 'react';
import {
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
  /** Show a deployment's agent in the console. */
  onOpenRun: (runId: string) => void;
  onClose: () => void;
}

/** The version to suggest for the next release: one patch past the highest
 *  published, so publishing again never collides with an existing version. */
export function nextVersion(published: readonly string[]): string {
  let highest: [number, number, number] | null = null;
  for (const version of published) {
    const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(version.trim());
    if (!match) continue;
    const parts: [number, number, number] = [Number(match[1]), Number(match[2]), Number(match[3])];
    if (!highest || parts[0] > highest[0]
      || (parts[0] === highest[0] && (parts[1] > highest[1]
        || (parts[1] === highest[1] && parts[2] > highest[2])))) {
      highest = parts;
    }
  }
  return highest ? `${highest[0]}.${highest[1]}.${highest[2] + 1}` : '0.1.0';
}

/** The deployment to show when the dialog opens: the newest active one. */
export function activeDeployment(
  deployments: readonly StudioDeploymentRecord[],
): StudioDeploymentRecord | null {
  return deployments
    .filter((deployment) => deployment.active && deployment.status === 'healthy')
    .reduce<StudioDeploymentRecord | null>(
      (newest, deployment) => (!newest || deployment.deployed_at > newest.deployed_at ? deployment : newest),
      null,
    );
}

/** A shell command that sends a deployed agent one message. */
export function invokeCommand(origin: string, deployment: StudioDeploymentRecord): string | null {
  const activation = deployment.binding_set?.activations?.find(
    (candidate) => candidate.kind === 'manual' || candidate.kind === 'api',
  );
  if (!activation) return null;
  const url = `${origin}/api/v1/studio/deployments/${deployment.id}/activations/${activation.id}/invoke`;
  return `curl -X POST ${url} \\\n  -H 'content-type: application/json' \\\n  -d '{"content":{"text":"Hello"}}'`;
}

function message(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function builtAt(build: PipelineBuildRecord): string {
  const when = new Date(build.created_at);
  const time = Number.isNaN(when.getTime()) ? build.created_at : when.toLocaleString();
  return `Built ${time} · ${build.snapshot_checksum.slice(0, 8)}`;
}

export function ReleaseDeploy({
  projectId,
  projectName,
  busy,
  onBusy,
  onComplete,
  onOpenRun,
  onClose,
}: Props) {
  const [loaded, setLoaded] = useState(false);
  const [builds, setBuilds] = useState<PipelineBuildRecord[]>([]);
  const [releases, setReleases] = useState<StudioReleaseRecord[]>([]);
  const [environments, setEnvironments] = useState<EnterpriseEnvironment[]>([]);
  const [buildId, setBuildId] = useState('');
  const [releaseId, setReleaseId] = useState('');
  const [environmentId, setEnvironmentId] = useState('');
  const [version, setVersion] = useState('0.1.0');
  const [result, setResult] = useState<StudioDeploymentRecord | null>(null);
  const [promotionEnvironmentId, setPromotionEnvironmentId] = useState('');
  const [working, setWorking] = useState<'publishing' | 'deploying' | 'promoting' | 'rolling back' | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const selectedRelease = useMemo(
    () => releases.find((release) => release.id === releaseId) ?? null,
    [releaseId, releases],
  );
  const environmentName = (id: string) =>
    environments.find((environment) => environment.id === id)?.name ?? 'its environment';
  const laterEnvironments = result
    ? environments.filter((environment) => environment.id !== result.environment_id)
    : [];

  const load = async () => {
    // Each list stands alone: one that cannot be read leaves the others usable.
    const [candidateBuilds, published, envs, deployments] = await Promise.allSettled([
      canonicalApi.previewCandidates(projectId),
      canonicalApi.releases(projectId),
      canonicalApi.environments(),
      canonicalApi.deployments(projectId),
    ]);
    const problems: string[] = [];
    const persisted = candidateBuilds.status === 'fulfilled'
      ? candidateBuilds.value.filter((build) => Boolean(build.output_artifact_id))
      : (problems.push(`Builds: ${message(candidateBuilds.reason)}`), []);
    const releaseList = published.status === 'fulfilled'
      ? published.value
      : (problems.push(`Releases: ${message(published.reason)}`), []);
    const active = envs.status === 'fulfilled'
      ? envs.value.filter((environment) => environment.status === 'active')
      : (problems.push(`Environments: ${message(envs.reason)}`), []);
    setBuilds(persisted);
    setReleases(releaseList);
    setEnvironments(active);
    setBuildId((current) => (persisted.some((build) => build.id === current) ? current : persisted[0]?.id ?? ''));
    setReleaseId((current) => (releaseList.some((release) => release.id === current) ? current : releaseList[0]?.id ?? ''));
    setEnvironmentId((current) => (active.some((environment) => environment.id === current) ? current : active[0]?.id ?? ''));
    setVersion(nextVersion(releaseList.map((release) => release.version)));
    if (deployments.status === 'fulfilled') {
      setResult((current) => current ?? activeDeployment(deployments.value));
    }
    setProblem(problems.length ? problems.join(' ') : null);
    setLoaded(true);
    return releaseList;
  };

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [projectId]);

  const act = async (
    phase: NonNullable<typeof working>,
    work: () => Promise<void>,
  ) => {
    onBusy(true);
    setWorking(phase);
    setProblem(null);
    try {
      await work();
    } catch (error) {
      setProblem(message(error));
    } finally {
      setWorking(null);
      onBusy(false);
    }
  };

  const publish = () => act('publishing', async () => {
    const build = builds.find((candidate) => candidate.id === buildId);
    if (!build) return;
    const release = await canonicalApi.publishRelease(projectId, {
      snapshot_id: build.snapshot_id,
      build_id: build.id,
      version: version.trim(),
      name: `${projectName} ${version.trim()}`,
      warnings: [],
      acknowledgements: [],
    });
    await load();
    setReleaseId(release.id);
    onComplete(`Release ${release.version} is published. Deploy it to start it.`);
  });

  const deploy = () => act('deploying', async () => {
    if (!selectedRelease || !environmentId) return;
    const releaseBuild = builds.find((build) => selectedRelease.compatible_build_ids.includes(build.id));
    if (!releaseBuild) {
      throw new Error('This release has no build left to start. Run the project again, then publish a new release.');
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
    await canonicalApi.validateDeployment(request);
    const deployment = await canonicalApi.deploy(request);
    setResult(deployment);
    onComplete(
      deployment.status === 'healthy'
        ? `${selectedRelease.version} is running on ${environmentName(environmentId)}.`
        : `${selectedRelease.version} did not pass its health check, so nothing changed.`,
    );
  });

  const promote = () => act('promoting', async () => {
    if (!result || !promotionEnvironmentId) return;
    const promoted = await canonicalApi.promoteDeployment(result.id, promotionEnvironmentId);
    setResult(promoted);
    onComplete(`Promoted to ${environmentName(promotionEnvironmentId)} after its health check.`);
  });

  const rollback = () => act('rolling back', async () => {
    if (!result) return;
    const rolledBack = await canonicalApi.rollbackDeployment(result.id);
    setResult(rolledBack);
    onComplete(`Rolled back. Revision ${rolledBack.deployment_revision} is running.`);
  });

  const invoke = result && result.status === 'healthy'
    ? invokeCommand(window.location.origin, result)
    : null;
  const resultRelease = result ? releases.find((release) => release.id === result.release_id) : undefined;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" role="dialog" aria-modal="true" aria-label="Release and deploy"
        onClick={(event) => event.stopPropagation()}>
        <div className="modal-head">
          <div>
            <h3>Release and deploy</h3>
            <p className="hint">Publish a build that Run checked, then start it. It goes live only once it starts and answers.</p>
          </div>
          <button className="btn" onClick={onClose}>Close</button>
        </div>
        <div className="modal-body">
          {problem && <p className="hint warn" role="alert">{problem}</p>}
          <div className="dest">
            <div className="dest-head"><b>1. Release</b></div>
            {!loaded ? (
              <p className="hint">Reading builds…</p>
            ) : builds.length === 0 ? (
              <p className="hint warn">Run the project once first. A release is made from the build that Run checked.</p>
            ) : (
              <>
                <label>Build
                  <select value={buildId} onChange={(event) => setBuildId(event.target.value)}>
                    {builds.map((build) => (
                      <option key={build.id} value={build.id}>{builtAt(build)}</option>
                    ))}
                  </select>
                </label>
                <label>Version
                  <input value={version} onChange={(event) => setVersion(event.target.value)}
                    placeholder="1.0.0" />
                </label>
                <button className="btn primary" disabled={busy || !buildId || !version.trim()}
                  onClick={() => void publish()}>
                  {working === 'publishing' ? 'Publishing…' : 'Publish release'}
                </button>
              </>
            )}
          </div>
          <div className="dest">
            <div className="dest-head"><b>2. Deploy</b></div>
            {releases.length === 0 ? (
              <p className="hint">Publish a release to deploy it.</p>
            ) : environments.length === 0 ? (
              <p className="hint warn">There is no environment to deploy to.</p>
            ) : (
              <>
                <label>Release
                  <select value={releaseId} onChange={(event) => setReleaseId(event.target.value)}>
                    {releases.map((release) => (
                      <option key={release.id} value={release.id}>
                        {release.version} · {release.snapshot_checksum.slice(0, 8)}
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
                  onClick={() => void deploy()}>
                  {working === 'deploying' ? 'Starting it and checking it answers…' : 'Deploy'}
                </button>
              </>
            )}
          </div>
          {result && (
            <div className={`dest${result.status === 'failed' ? ' blocked' : ''}`} aria-live="polite">
              <div className="dest-head">
                <b>
                  {result.status === 'healthy'
                    ? `Running on ${environmentName(result.environment_id)}`
                    : 'Health check failed'}
                </b>
                <span className={`chip ${result.status === 'healthy' ? 'good' : 'warn'}`}>
                  {result.status}
                </span>
              </div>
              <p className="hint">
                {resultRelease ? `Release ${resultRelease.version} · ` : ''}revision {result.deployment_revision}
              </p>
              {result.failure && <p className="hint warn">{result.failure}</p>}
              {result.status === 'failed' && (
                <p className="hint">The previous deployment, if there was one, is still running.</p>
              )}
              {result.status === 'healthy' && (
                <>
                  {result.runtime_session_id && (
                    <button className="btn primary" onClick={() => {
                      onOpenRun(result.runtime_session_id!);
                      onClose();
                    }}>Talk to it in the console</button>
                  )}
                  {invoke && (
                    <>
                      <p className="hint">Or send it a message from a script. The reply appears in its console.</p>
                      <pre className="invoke-command">{invoke}</pre>
                      <button className="btn" onClick={() => void navigator.clipboard?.writeText(invoke)}>
                        Copy command
                      </button>
                    </>
                  )}
                  {laterEnvironments.length > 0 && (
                    <label>Promote to
                      <select value={promotionEnvironmentId} onChange={(event) => setPromotionEnvironmentId(event.target.value)}>
                        <option value="">Choose an environment</option>
                        {laterEnvironments.map((environment) => (
                          <option key={environment.id} value={environment.id}>{environment.name}</option>
                        ))}
                      </select>
                    </label>
                  )}
                  <div className="deploy-actions">
                    {laterEnvironments.length > 0 && (
                      <button className="btn" disabled={busy || !promotionEnvironmentId}
                        onClick={() => void promote()}>
                        {working === 'promoting' ? 'Promoting…' : 'Promote'}
                      </button>
                    )}
                    {result.previous_deployment_id && (
                      <button className="btn" disabled={busy} onClick={() => void rollback()}>
                        {working === 'rolling back' ? 'Rolling back…' : 'Roll back'}
                      </button>
                    )}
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
