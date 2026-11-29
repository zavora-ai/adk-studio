//! Resolution of authored project references into immutable execution content.

use crate::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use uuid::Uuid;

/// Runnable discriminator retained after authored references are locked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnableKind {
    Agent,
    Workflow,
    Team,
}

/// Immutable origin of a locked component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LockedComponentOrigin {
    Local {
        project_id: Uuid,
        revision: u64,
    },
    Package {
        package_id: Uuid,
        version: semver::Version,
        package_release_id: Uuid,
        export_id: Uuid,
        package_checksum: Sha256Digest,
    },
}

/// An authored runnable reference after exact source and schema versions resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedRunnableRef {
    pub runnable_kind: RunnableKind,
    pub component_id: Uuid,
    pub origin: LockedComponentOrigin,
    pub source_checksum: Sha256Digest,
    pub schema_version: SchemaVersion,
    pub adk_version: semver::Version,
}

/// The only locator a runtime receives; it cannot follow mutable project refs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeRunnableLocator {
    pub snapshot_id: Uuid,
    pub entrypoint_id: Uuid,
    pub component: LockedRunnableRef,
}

/// Why one locked component is reachable from another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DependencyRole {
    EntrypointRoot,
    TeamMember,
    HandoffTarget,
    DelegatedTool,
    WorkflowNode,
    Subgraph,
}

/// One directed edge in the complete reachable dependency graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedDependencyEdge {
    pub consumer_path: String,
    pub role: DependencyRole,
    pub from: Option<LockedRunnableRef>,
    pub to: LockedRunnableRef,
}

/// Non-runnable package resource retained in the exact dependency lock.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedPackageResource {
    pub resource_kind: LockedResourceKind,
    pub resource_key: String,
    pub package_id: Uuid,
    pub version: semver::Version,
    pub package_release_id: Uuid,
    pub export_id: Uuid,
    pub package_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
}

/// Kinds of independently exported non-runnable package resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockedResourceKind {
    Tool,
    Service,
}

/// Exact component graph used by an execution snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyLock {
    pub adk_version: semver::Version,
    pub components: BTreeMap<Uuid, LockedRunnableRef>,
    pub edges: Vec<LockedDependencyEdge>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub resources: BTreeMap<String, LockedPackageResource>,
    pub checksum: Sha256Digest,
}

/// Deployment-independent binding categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingKind {
    Model,
    Credential,
    Service,
    Session,
    Memory,
    Artifact,
    Checkpoint,
    Retrieval,
    Mcp,
    Sandbox,
    Network,
    Config,
}

/// A secret-safe binding requirement with every reachable consumer path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedBindingRequirement {
    pub kind: BindingKind,
    pub key: String,
    pub requirement: JsonValue,
    pub consumers: BTreeSet<String>,
}

/// Target capability decision recorded before any build begins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CapabilityResolution {
    Supported,
    Unsupported { reason: String },
    RequiresBinding { binding_key: String },
}

/// Build/runtime profile selected without prescribing a pipeline strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotTarget {
    Native,
    Managed,
}

/// Deterministic resolver options that participate in snapshot identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotOptions {
    pub target: SnapshotTarget,
    pub entrypoint_ids: BTreeSet<Uuid>,
}

/// Frozen public entrypoint plus everything required to bind it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedEntrypointManifest {
    pub entrypoint_id: Uuid,
    pub key: StableKey,
    pub root: LockedRunnableRef,
    pub interface: EntrypointInterface,
    pub activations: Vec<ActivationDefinition>,
    pub invocation: InvocationPolicy,
    pub session: SessionPolicy,
    pub protocol_requirements: Vec<ProtocolRequirement>,
    pub bindings: Vec<ResolvedBindingRequirement>,
    pub capabilities: BTreeMap<String, CapabilityResolution>,
    pub dependency_lock_checksum: Sha256Digest,
    pub source_checksum: Sha256Digest,
    pub manifest_checksum: Sha256Digest,
}

/// Self-contained immutable content stored separately from mutable projects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutionSnapshotContent {
    pub schema_version: SchemaVersion,
    pub project_id: Uuid,
    pub project_revision: u64,
    pub target: SnapshotTarget,
    pub options: SnapshotOptions,
    pub source: StudioProjectDocument,
    pub source_checksum: Sha256Digest,
    pub dependency_lock: DependencyLock,
    pub entrypoints: BTreeMap<Uuid, ResolvedEntrypointManifest>,
    pub snapshot_checksum: Sha256Digest,
}

/// Stable resolver failures suitable for API and UI rendering.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotResolutionError {
    #[error("snapshot_entrypoint_missing: entrypoint `{0}` does not exist")]
    EntrypointMissing(Uuid),
    #[error("snapshot_entrypoint_required: select at least one entrypoint")]
    EntrypointRequired,
    #[error(
        "snapshot_component_missing: {kind:?} `{component_id}` referenced at {path} does not exist"
    )]
    ComponentMissing {
        kind: RunnableKind,
        component_id: Uuid,
        path: String,
    },
    #[error(
        "snapshot_package_resolution_unavailable: package reference at {0} requires a package registry"
    )]
    PackageResolutionUnavailable(String),
    #[error(
        "snapshot_package_invalid: package `{package_id}` version `{version}` failed verification: {reason}"
    )]
    PackageInvalid {
        package_id: Uuid,
        version: semver::Version,
        reason: String,
    },
    #[error("snapshot_package_access_denied: package `{package_id}` version `{version}`: {reason}")]
    PackageAccessDenied {
        package_id: Uuid,
        version: semver::Version,
        reason: String,
    },
    #[error("snapshot_package_revoked: package `{package_id}` version `{version}`: {reason}")]
    PackageRevoked {
        package_id: Uuid,
        version: semver::Version,
        reason: String,
    },
    #[error(
        "snapshot_package_export_missing: export `{export_id}` is absent from package `{package_id}` version `{version}`"
    )]
    PackageExportMissing {
        package_id: Uuid,
        version: semver::Version,
        export_id: Uuid,
    },
    #[error(
        "snapshot_package_role_incompatible: export `{export_id}` does not support role `{role:?}` at {path}"
    )]
    PackageRoleIncompatible {
        export_id: Uuid,
        role: DependencyRole,
        path: String,
    },
    #[error(
        "snapshot_package_component_conflict: component `{component_id}` has conflicting immutable definitions"
    )]
    PackageComponentConflict { component_id: Uuid },
    #[error(
        "snapshot_package_dependency_mismatch: package `{package_id}` version `{version}` did not match its declared release/checksum"
    )]
    PackageDependencyMismatch {
        package_id: Uuid,
        version: semver::Version,
    },
    #[error("snapshot_component_cycle: runnable dependency cycle includes component `{0}`")]
    ComponentCycle(Uuid),
    #[error(
        "snapshot_binding_missing: {kind:?} binding `{key}` referenced at {path} is not declared"
    )]
    BindingMissing {
        kind: BindingKind,
        key: String,
        path: String,
    },
    #[error(
        "snapshot_binding_conflict: {kind:?} binding `{key}` has conflicting reachable requirements at {consumers:?}"
    )]
    BindingConflict {
        kind: BindingKind,
        key: String,
        consumers: BTreeSet<String>,
    },
    #[error("snapshot_invalid_reachable_document: {0}")]
    InvalidReachableDocument(String),
    #[error(transparent)]
    Checksum(#[from] ChecksumError),
}

/// Resolve selected entrypoints into deterministic, layout-free snapshot content.
pub fn resolve_execution_snapshot(
    project: &StudioProjectDocument,
    project_revision: u64,
    options: SnapshotOptions,
) -> Result<ExecutionSnapshotContent, SnapshotResolutionError> {
    if options.entrypoint_ids.is_empty() {
        return Err(SnapshotResolutionError::EntrypointRequired);
    }
    let mut resolver = Resolver::new(project, project_revision)?;
    for entrypoint_id in &options.entrypoint_ids {
        let entrypoint = project
            .entrypoints
            .get(entrypoint_id)
            .ok_or(SnapshotResolutionError::EntrypointMissing(*entrypoint_id))?;
        resolver.enqueue(
            None,
            &entrypoint.runnable,
            DependencyRole::EntrypointRoot,
            format!("entrypoints.{entrypoint_id}.runnable"),
        )?;
        resolver.collect_entrypoint_bindings(entrypoint, format!("entrypoints.{entrypoint_id}"))?;
    }
    resolver.walk()?;
    let source = resolver.pruned_source(&options.entrypoint_ids);
    let findings = validate_document(&source);
    if !findings.is_empty() {
        return Err(SnapshotResolutionError::InvalidReachableDocument(
            findings
                .into_iter()
                .map(|f| format!("{} at {}", f.code, f.path))
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    let source_checksum = executable_checksum(&source)?;
    for component in resolver.components.values_mut() {
        component.source_checksum = source_checksum.clone();
    }
    for edge in &mut resolver.edges {
        edge.to.source_checksum = source_checksum.clone();
        if let Some(from) = &mut edge.from {
            from.source_checksum = source_checksum.clone();
        }
    }
    let lock_checksum = digest(&(
        semver::Version::new(2, 0, 0),
        &resolver.components,
        &resolver.edges,
        BTreeMap::<String, LockedPackageResource>::new(),
    ))?;
    let dependency_lock = DependencyLock {
        adk_version: semver::Version::new(2, 0, 0),
        components: resolver.components,
        edges: resolver.edges,
        resources: BTreeMap::new(),
        checksum: lock_checksum.clone(),
    };
    let bindings = resolver.bindings.into_values().collect::<Vec<_>>();
    let mut capabilities: BTreeMap<String, CapabilityResolution> = resolver
        .capabilities
        .into_iter()
        .map(|value| {
            let resolution = resolve_target_capability(options.target, &value);
            (value, resolution)
        })
        .collect();
    for binding in &bindings {
        capabilities.insert(
            format!("binding.{:?}.{}", binding.kind, binding.key).to_lowercase(),
            CapabilityResolution::RequiresBinding {
                binding_key: binding.key.clone(),
            },
        );
    }
    let mut entrypoints = BTreeMap::new();
    for entrypoint_id in &options.entrypoint_ids {
        let entrypoint = source
            .entrypoints
            .get(entrypoint_id)
            .expect("selected entrypoint retained");
        let root = lock_runnable(
            project,
            project_revision,
            &entrypoint.runnable,
            &source_checksum,
            "entrypoint root",
        )?;
        let mut manifest = ResolvedEntrypointManifest {
            entrypoint_id: *entrypoint_id,
            key: entrypoint.key.clone(),
            root,
            interface: entrypoint.interface.clone(),
            activations: entrypoint.activations.clone(),
            invocation: entrypoint.invocation.clone(),
            session: entrypoint.session.clone(),
            protocol_requirements: entrypoint.protocol_requirements.clone(),
            bindings: bindings.clone(),
            capabilities: capabilities.clone(),
            dependency_lock_checksum: lock_checksum.clone(),
            source_checksum: source_checksum.clone(),
            manifest_checksum: digest(&"pending")?,
        };
        manifest.manifest_checksum = digest(&ManifestChecksumInput::from(&manifest))?;
        entrypoints.insert(*entrypoint_id, manifest);
    }
    let snapshot_checksum = digest(&SnapshotChecksumInput {
        schema_version: source.schema_version,
        target: options.target,
        options: &options,
        source_checksum: &source_checksum,
        package_dependency_checksum: &package_dependency_checksum(&dependency_lock)?,
    })?;
    Ok(ExecutionSnapshotContent {
        schema_version: source.schema_version,
        project_id: source.project_id,
        project_revision,
        target: options.target,
        options,
        source,
        source_checksum,
        dependency_lock,
        entrypoints,
        snapshot_checksum,
    })
}

/// Resolve exact package releases into a self-contained snapshot. The returned
/// content embeds every reachable package definition, so workers do not query
/// a project or registry while building or running it.
pub fn resolve_execution_snapshot_with_packages(
    project: &StudioProjectDocument,
    project_revision: u64,
    options: SnapshotOptions,
    packages: &[ResolvedComponentPackage],
) -> Result<ExecutionSnapshotContent, SnapshotResolutionError> {
    let prepared = materialize_packages(project, packages)?;
    let mut snapshot = resolve_execution_snapshot(&prepared.project, project_revision, options)?;

    for component in snapshot.dependency_lock.components.values_mut() {
        if let Some(origin) = prepared.origins.get(&component.component_id) {
            component.origin = origin.locked_origin.clone();
            component.source_checksum = origin.package_content_checksum.clone();
        }
    }
    for edge in &snapshot.dependency_lock.edges {
        if let Some(export) = prepared.export_roots.get(&edge.to.component_id)
            && !export.supported_roles.contains(&edge.role)
        {
            return Err(SnapshotResolutionError::PackageRoleIncompatible {
                export_id: export.id,
                role: edge.role,
                path: edge.consumer_path.clone(),
            });
        }
    }
    reject_dependency_cycles(&snapshot.dependency_lock.edges)?;
    for edge in &mut snapshot.dependency_lock.edges {
        if let Some(component) = snapshot
            .dependency_lock
            .components
            .get(&edge.to.component_id)
        {
            edge.to = component.clone();
        }
        if let Some(from) = &edge.from
            && let Some(component) = snapshot.dependency_lock.components.get(&from.component_id)
        {
            edge.from = Some(component.clone());
        }
    }
    for tool_id in snapshot.source.tools.keys() {
        if let Some(origin) = prepared.tool_origins.get(tool_id) {
            snapshot
                .dependency_lock
                .resources
                .insert(format!("tool:{tool_id}"), origin.clone());
        }
    }
    for service_key in snapshot.source.service_requirements.keys() {
        if let Some(origin) = prepared.service_origins.get(service_key) {
            snapshot
                .dependency_lock
                .resources
                .insert(format!("service:{service_key}"), origin.clone());
        }
    }
    snapshot.dependency_lock.checksum = digest(&(
        &snapshot.dependency_lock.adk_version,
        &snapshot.dependency_lock.components,
        &snapshot.dependency_lock.edges,
        &snapshot.dependency_lock.resources,
    ))?;
    for manifest in snapshot.entrypoints.values_mut() {
        if let Some(component) = snapshot
            .dependency_lock
            .components
            .get(&manifest.root.component_id)
        {
            manifest.root = component.clone();
        }
        manifest.dependency_lock_checksum = snapshot.dependency_lock.checksum.clone();
        manifest.manifest_checksum = digest(&ManifestChecksumInput::from(&*manifest))?;
    }
    snapshot.snapshot_checksum = digest(&SnapshotChecksumInput {
        schema_version: snapshot.schema_version,
        target: snapshot.target,
        options: &snapshot.options,
        source_checksum: &snapshot.source_checksum,
        package_dependency_checksum: &package_dependency_checksum(&snapshot.dependency_lock)?,
    })?;
    Ok(snapshot)
}

/// Resolve a canonical capability against the checked-in target adapter
/// contract. This function is the source consumed by snapshot manifests; an
/// emitter must still fail closed if an unsupported authored sub-mode reaches
/// generation.
pub fn resolve_target_capability(target: SnapshotTarget, capability: &str) -> CapabilityResolution {
    let supported = match target {
        SnapshotTarget::Native => matches!(
            capability,
            "agent.llm"
                | "agent.code_act"
                | "agent.sequential"
                | "agent.parallel"
                | "agent.loop"
                | "agent.conditional"
                | "agent.llm_conditional"
                | "model.openai"
                | "model.gemini"
                | "model.anthropic"
                | "workflow.declarative"
                | "workflow.action.trigger"
                | "workflow.action.set"
                | "workflow.action.transform"
                | "workflow.action.switch"
                | "workflow.action.loop"
                | "workflow.action.merge"
                | "workflow.action.wait"
                | "team.execution"
                | "team.topology.supervisor"
                | "sessions"
        ),
        SnapshotTarget::Managed => false,
    };
    if supported {
        CapabilityResolution::Supported
    } else {
        CapabilityResolution::Unsupported {
            reason: format!(
                "target_capability_unsupported: no verified {target:?} target adapter exists for `{capability}`"
            ),
        }
    }
}

#[derive(Serialize)]
struct ManifestChecksumInput<'a> {
    entrypoint_id: Uuid,
    key: &'a StableKey,
    root: &'a LockedRunnableRef,
    interface: &'a EntrypointInterface,
    activations: &'a [ActivationDefinition],
    invocation: &'a InvocationPolicy,
    session: &'a SessionPolicy,
    protocols: &'a [ProtocolRequirement],
    bindings: &'a [ResolvedBindingRequirement],
    capabilities: &'a BTreeMap<String, CapabilityResolution>,
    lock_checksum: &'a Sha256Digest,
    source_checksum: &'a Sha256Digest,
}

impl<'a> From<&'a ResolvedEntrypointManifest> for ManifestChecksumInput<'a> {
    fn from(value: &'a ResolvedEntrypointManifest) -> Self {
        Self {
            entrypoint_id: value.entrypoint_id,
            key: &value.key,
            root: &value.root,
            interface: &value.interface,
            activations: &value.activations,
            invocation: &value.invocation,
            session: &value.session,
            protocols: &value.protocol_requirements,
            bindings: &value.bindings,
            capabilities: &value.capabilities,
            lock_checksum: &value.dependency_lock_checksum,
            source_checksum: &value.source_checksum,
        }
    }
}

#[derive(Serialize)]
struct SnapshotChecksumInput<'a> {
    schema_version: SchemaVersion,
    target: SnapshotTarget,
    options: &'a SnapshotOptions,
    source_checksum: &'a Sha256Digest,
    package_dependency_checksum: &'a Sha256Digest,
}

fn package_dependency_checksum(lock: &DependencyLock) -> Result<Sha256Digest, ChecksumError> {
    let components = lock
        .components
        .iter()
        .filter_map(|(component_id, component)| match &component.origin {
            LockedComponentOrigin::Package {
                package_id,
                version,
                package_release_id,
                export_id,
                package_checksum,
            } => Some((
                *component_id,
                *package_id,
                version,
                *package_release_id,
                *export_id,
                package_checksum,
            )),
            LockedComponentOrigin::Local { .. } => None,
        })
        .collect::<Vec<_>>();
    digest(&(components, &lock.resources))
}

fn digest(value: &impl Serialize) -> Result<Sha256Digest, ChecksumError> {
    Ok(
        Sha256Digest::new(hex::encode(Sha256::digest(normalized_json(value)?)))
            .expect("SHA-256 output is canonical"),
    )
}

#[derive(Clone)]
struct MaterializedPackageOrigin {
    locked_origin: LockedComponentOrigin,
    package_content_checksum: Sha256Digest,
}

struct MaterializedPackages {
    project: StudioProjectDocument,
    origins: BTreeMap<Uuid, MaterializedPackageOrigin>,
    export_roots: BTreeMap<Uuid, ComponentExport>,
    tool_origins: BTreeMap<Uuid, LockedPackageResource>,
    service_origins: BTreeMap<StableKey, LockedPackageResource>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct PackageCoordinate {
    package_id: Uuid,
    version: semver::Version,
}

#[derive(Debug, Clone)]
struct PackageReference {
    coordinate: PackageCoordinate,
    export_id: Uuid,
}

fn materialize_packages(
    project: &StudioProjectDocument,
    packages: &[ResolvedComponentPackage],
) -> Result<MaterializedPackages, SnapshotResolutionError> {
    let registry = packages
        .iter()
        .map(|entry| {
            (
                PackageCoordinate {
                    package_id: entry.package.package_id,
                    version: entry.package.version.clone(),
                },
                entry,
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut materialized = project.clone();
    let mut imported = BTreeSet::new();
    let mut origins = BTreeMap::new();
    let mut export_roots = BTreeMap::new();
    let mut replacements = BTreeMap::new();
    let mut tool_origins = BTreeMap::new();
    let mut service_origins = BTreeMap::new();
    let mut service_aliases = BTreeMap::new();

    loop {
        let service_references =
            extract_service_package_references(&mut materialized, &mut service_aliases);
        let value = serde_json::to_value(&materialized).map_err(|error| {
            SnapshotResolutionError::InvalidReachableDocument(error.to_string())
        })?;
        let mut references = Vec::new();
        collect_package_references(&value, &mut references);
        references.extend(service_references);
        let pending = references
            .iter()
            .filter(|reference| registry.contains_key(&reference.coordinate))
            .map(|reference| reference.coordinate.clone())
            .filter(|coordinate| !imported.contains(coordinate))
            .collect::<BTreeSet<_>>();
        if pending.is_empty() {
            let mut rewritten = value;
            rewrite_package_references(&mut rewritten, &replacements);
            materialized = serde_json::from_value(rewritten).map_err(|error| {
                SnapshotResolutionError::InvalidReachableDocument(error.to_string())
            })?;
            materialize_service_aliases(
                &mut materialized,
                &registry,
                &service_aliases,
                &mut service_origins,
            )?;
            break;
        }
        for coordinate in pending {
            let entry = registry[&coordinate];
            verify_package_access(entry)?;
            entry
                .package
                .verify()
                .map_err(|error| SnapshotResolutionError::PackageInvalid {
                    package_id: coordinate.package_id,
                    version: coordinate.version.clone(),
                    reason: error.to_string(),
                })?;
            for reference in references
                .iter()
                .filter(|reference| reference.coordinate == coordinate)
            {
                if !entry.package.exports.contains_key(&reference.export_id)
                    && !entry
                        .package
                        .tool_exports
                        .contains_key(&reference.export_id)
                    && !entry
                        .package
                        .service_exports
                        .contains_key(&reference.export_id)
                {
                    return Err(SnapshotResolutionError::PackageExportMissing {
                        package_id: coordinate.package_id,
                        version: coordinate.version.clone(),
                        export_id: reference.export_id,
                    });
                }
            }
            validate_declared_dependencies(&entry.package, &registry)?;
            merge_package_content(&mut materialized, &entry.package)?;
            let fallback_export_id = entry
                .package
                .exports
                .keys()
                .chain(entry.package.tool_exports.keys())
                .chain(entry.package.service_exports.keys())
                .next()
                .copied()
                .ok_or(SnapshotResolutionError::PackageInvalid {
                    package_id: coordinate.package_id,
                    version: coordinate.version.clone(),
                    reason: "component_package_export_required".into(),
                })?;
            for (component_id, locked_component) in &entry.package.dependency_lock.components {
                let export_id = entry
                    .package
                    .exports
                    .values()
                    .find(|export| export.runnable.local_id() == Some(*component_id))
                    .map(|export| export.id)
                    .unwrap_or(fallback_export_id);
                let (locked_origin, package_content_checksum) = match &locked_component.origin {
                    LockedComponentOrigin::Package { .. } => (
                        locked_component.origin.clone(),
                        locked_component.source_checksum.clone(),
                    ),
                    LockedComponentOrigin::Local { .. } => (
                        LockedComponentOrigin::Package {
                            package_id: entry.package.package_id,
                            version: entry.package.version.clone(),
                            package_release_id: entry.package.release_id,
                            export_id,
                            package_checksum: entry.package.package_checksum.clone(),
                        },
                        entry.package.content_checksum.clone(),
                    ),
                };
                let next = MaterializedPackageOrigin {
                    locked_origin,
                    package_content_checksum,
                };
                if origins.insert(*component_id, next).is_some() {
                    return Err(SnapshotResolutionError::PackageComponentConflict {
                        component_id: *component_id,
                    });
                }
            }
            for resource in entry.package.dependency_lock.resources.values() {
                match resource.resource_kind {
                    LockedResourceKind::Tool => {
                        if let Ok(id) = Uuid::parse_str(&resource.resource_key) {
                            tool_origins.insert(id, resource.clone());
                        }
                    }
                    LockedResourceKind::Service => {
                        if let Ok(key) = StableKey::new(&resource.resource_key) {
                            service_origins.insert(key, resource.clone());
                        }
                    }
                }
            }
            for export in entry.package.exports.values() {
                let component_id = export.runnable.local_id().ok_or(
                    SnapshotResolutionError::PackageExportMissing {
                        package_id: entry.package.package_id,
                        version: entry.package.version.clone(),
                        export_id: export.id,
                    },
                )?;
                export_roots.insert(component_id, export.clone());
                replacements.insert(
                    (
                        entry.package.package_id,
                        entry.package.version.clone(),
                        export.id,
                    ),
                    component_id,
                );
            }
            for export in entry.package.tool_exports.values() {
                replacements.insert(
                    (
                        entry.package.package_id,
                        entry.package.version.clone(),
                        export.id,
                    ),
                    export.tool_id,
                );
                tool_origins.insert(
                    export.tool_id,
                    locked_resource(
                        &entry.package,
                        export.id,
                        LockedResourceKind::Tool,
                        export.tool_id.to_string(),
                    ),
                );
            }
            for export in entry.package.service_exports.values() {
                service_origins.insert(
                    export.service_key.clone(),
                    locked_resource(
                        &entry.package,
                        export.id,
                        LockedResourceKind::Service,
                        export.service_key.to_string(),
                    ),
                );
            }
            imported.insert(coordinate);
        }
        let mut rewritten = serde_json::to_value(&materialized).map_err(|error| {
            SnapshotResolutionError::InvalidReachableDocument(error.to_string())
        })?;
        rewrite_package_references(&mut rewritten, &replacements);
        materialized = serde_json::from_value(rewritten).map_err(|error| {
            SnapshotResolutionError::InvalidReachableDocument(error.to_string())
        })?;
        materialize_service_aliases(
            &mut materialized,
            &registry,
            &service_aliases,
            &mut service_origins,
        )?;
    }

    Ok(MaterializedPackages {
        project: materialized,
        origins,
        export_roots,
        tool_origins,
        service_origins,
    })
}

type ServicePackageAliases = BTreeMap<StableKey, (PackageCoordinate, Uuid)>;

fn extract_service_package_references(
    project: &mut StudioProjectDocument,
    aliases: &mut ServicePackageAliases,
) -> Vec<PackageReference> {
    let package_services = project
        .service_requirements
        .iter()
        .filter_map(|(key, requirement)| match requirement {
            ServiceRequirement::Package {
                package_id,
                version,
                export_id,
            } => Some((
                key.clone(),
                PackageCoordinate {
                    package_id: *package_id,
                    version: version.clone(),
                },
                *export_id,
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    for (key, coordinate, export_id) in &package_services {
        project.service_requirements.remove(key);
        aliases.insert(key.clone(), (coordinate.clone(), *export_id));
    }
    package_services
        .into_iter()
        .map(|(_, coordinate, export_id)| PackageReference {
            coordinate,
            export_id,
        })
        .collect()
}

fn materialize_service_aliases(
    project: &mut StudioProjectDocument,
    registry: &BTreeMap<PackageCoordinate, &ResolvedComponentPackage>,
    aliases: &ServicePackageAliases,
    origins: &mut BTreeMap<StableKey, LockedPackageResource>,
) -> Result<(), SnapshotResolutionError> {
    for (alias, (coordinate, export_id)) in aliases {
        let entry = registry.get(coordinate).ok_or_else(|| {
            SnapshotResolutionError::PackageResolutionUnavailable(format!(
                "service_requirements.{alias}"
            ))
        })?;
        let export = entry.package.service_exports.get(export_id).ok_or(
            SnapshotResolutionError::PackageExportMissing {
                package_id: coordinate.package_id,
                version: coordinate.version.clone(),
                export_id: *export_id,
            },
        )?;
        let requirement = entry
            .package
            .content
            .service_requirements
            .get(&export.service_key)
            .ok_or(SnapshotResolutionError::PackageExportMissing {
                package_id: coordinate.package_id,
                version: coordinate.version.clone(),
                export_id: *export_id,
            })?
            .clone();
        if let Some(existing) = project.service_requirements.get(alias) {
            if existing != &requirement {
                return Err(SnapshotResolutionError::InvalidReachableDocument(format!(
                    "package service requirement `{alias}` conflicts with another source"
                )));
            }
        } else {
            project
                .service_requirements
                .insert(alias.clone(), requirement);
        }
        origins.insert(
            alias.clone(),
            locked_resource(
                &entry.package,
                *export_id,
                LockedResourceKind::Service,
                alias.to_string(),
            ),
        );
    }
    Ok(())
}

fn locked_resource(
    package: &ComponentPackage,
    export_id: Uuid,
    resource_kind: LockedResourceKind,
    resource_key: String,
) -> LockedPackageResource {
    LockedPackageResource {
        resource_kind,
        resource_key,
        package_id: package.package_id,
        version: package.version.clone(),
        package_release_id: package.release_id,
        export_id,
        package_checksum: package.package_checksum.clone(),
        source_checksum: package.content_checksum.clone(),
    }
}

fn verify_package_access(entry: &ResolvedComponentPackage) -> Result<(), SnapshotResolutionError> {
    match &entry.access {
        ComponentPackageAccess::Allowed | ComponentPackageAccess::Yanked => Ok(()),
        ComponentPackageAccess::Denied(reason) => {
            Err(SnapshotResolutionError::PackageAccessDenied {
                package_id: entry.package.package_id,
                version: entry.package.version.clone(),
                reason: reason.clone(),
            })
        }
        ComponentPackageAccess::Revoked(reason) => Err(SnapshotResolutionError::PackageRevoked {
            package_id: entry.package.package_id,
            version: entry.package.version.clone(),
            reason: reason.clone(),
        }),
    }
}

fn validate_declared_dependencies(
    package: &ComponentPackage,
    registry: &BTreeMap<PackageCoordinate, &ResolvedComponentPackage>,
) -> Result<(), SnapshotResolutionError> {
    for dependency in &package.transitive_packages {
        let coordinate = PackageCoordinate {
            package_id: dependency.package_id,
            version: dependency.version.clone(),
        };
        let Some(resolved) = registry.get(&coordinate) else {
            return Err(SnapshotResolutionError::PackageDependencyMismatch {
                package_id: dependency.package_id,
                version: dependency.version.clone(),
            });
        };
        verify_package_access(resolved)?;
        resolved
            .package
            .verify()
            .map_err(|error| SnapshotResolutionError::PackageInvalid {
                package_id: dependency.package_id,
                version: dependency.version.clone(),
                reason: error.to_string(),
            })?;
        if resolved.package.release_id != dependency.release_id
            || resolved.package.package_checksum != dependency.checksum
        {
            return Err(SnapshotResolutionError::PackageDependencyMismatch {
                package_id: dependency.package_id,
                version: dependency.version.clone(),
            });
        }
    }
    Ok(())
}

fn collect_package_references(value: &JsonValue, references: &mut Vec<PackageReference>) {
    match value {
        JsonValue::Array(values) => {
            for value in values {
                collect_package_references(value, references);
            }
        }
        JsonValue::Object(values) => {
            if values.get("kind").and_then(JsonValue::as_str) == Some("package")
                && let (Some(package_id), Some(version), Some(export_id)) = (
                    values
                        .get("package_id")
                        .and_then(JsonValue::as_str)
                        .and_then(|value| Uuid::parse_str(value).ok()),
                    values
                        .get("version")
                        .and_then(JsonValue::as_str)
                        .and_then(|value| semver::Version::parse(value).ok()),
                    values
                        .get("export_id")
                        .and_then(JsonValue::as_str)
                        .and_then(|value| Uuid::parse_str(value).ok()),
                )
            {
                references.push(PackageReference {
                    coordinate: PackageCoordinate {
                        package_id,
                        version,
                    },
                    export_id,
                });
            }
            for value in values.values() {
                collect_package_references(value, references);
            }
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {}
    }
}

fn rewrite_package_references(
    value: &mut JsonValue,
    replacements: &BTreeMap<(Uuid, semver::Version, Uuid), Uuid>,
) {
    match value {
        JsonValue::Array(values) => {
            for value in values {
                rewrite_package_references(value, replacements);
            }
        }
        JsonValue::Object(values) => {
            let packaged_tool = values
                .contains_key("tool_id")
                .then(|| values.get("source"))
                .flatten()
                .and_then(JsonValue::as_object)
                .and_then(package_reference_parts);
            if let Some(reference) = packaged_tool
                && let Some(component_id) = replacements.get(&reference)
            {
                values.insert(
                    "tool_id".into(),
                    JsonValue::String(component_id.to_string()),
                );
                values.remove("source");
                return;
            }
            let reference = if values.get("kind").and_then(JsonValue::as_str) == Some("package") {
                package_reference_parts(values)
            } else {
                None
            };
            if let Some(reference) = reference
                && let Some(component_id) = replacements.get(&reference)
            {
                values.clear();
                values.insert("kind".into(), JsonValue::String("local".into()));
                values.insert(
                    "component_id".into(),
                    JsonValue::String(component_id.to_string()),
                );
                return;
            }
            for value in values.values_mut() {
                rewrite_package_references(value, replacements);
            }
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {}
    }
}

fn package_reference_parts(
    values: &serde_json::Map<String, JsonValue>,
) -> Option<(Uuid, semver::Version, Uuid)> {
    Some((
        values
            .get("package_id")
            .and_then(JsonValue::as_str)
            .and_then(|value| Uuid::parse_str(value).ok())?,
        values
            .get("version")
            .and_then(JsonValue::as_str)
            .and_then(|value| semver::Version::parse(value).ok())?,
        values
            .get("export_id")
            .and_then(JsonValue::as_str)
            .and_then(|value| Uuid::parse_str(value).ok())?,
    ))
}

fn merge_package_content(
    destination: &mut StudioProjectDocument,
    package: &ComponentPackage,
) -> Result<(), SnapshotResolutionError> {
    macro_rules! merge_uuid_map {
        ($field:ident) => {
            for (id, value) in &package.content.$field {
                if destination
                    .$field
                    .insert(*id, value.clone())
                    .is_some_and(|existing| existing != *value)
                {
                    return Err(SnapshotResolutionError::PackageComponentConflict {
                        component_id: *id,
                    });
                }
            }
        };
    }
    merge_uuid_map!(agents);
    merge_uuid_map!(workflows);
    merge_uuid_map!(teams);
    merge_uuid_map!(tools);
    merge_uuid_map!(toolsets);
    merge_uuid_map!(skills);
    merge_uuid_map!(guardrails);
    merge_uuid_map!(retrieval_pipelines);
    merge_uuid_map!(extensions);
    for (key, value) in &package.content.service_requirements {
        if destination
            .service_requirements
            .insert(key.clone(), value.clone())
            .is_some_and(|existing| existing != *value)
        {
            return Err(SnapshotResolutionError::InvalidReachableDocument(format!(
                "package service requirement `{key}` conflicts with another source"
            )));
        }
    }
    for (key, value) in &package.content.credential_requirements {
        if destination
            .credential_requirements
            .insert(key.clone(), value.clone())
            .is_some_and(|existing| existing != *value)
        {
            return Err(SnapshotResolutionError::InvalidReachableDocument(format!(
                "package credential requirement `{key}` conflicts with another source"
            )));
        }
    }
    Ok(())
}

fn reject_dependency_cycles(edges: &[LockedDependencyEdge]) -> Result<(), SnapshotResolutionError> {
    let mut adjacency = BTreeMap::<Uuid, BTreeSet<Uuid>>::new();
    for edge in edges {
        if let Some(from) = &edge.from {
            adjacency
                .entry(from.component_id)
                .or_default()
                .insert(edge.to.component_id);
        }
    }
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    for node in adjacency.keys().copied().collect::<Vec<_>>() {
        detect_cycle(node, &adjacency, &mut visiting, &mut visited)?;
    }
    Ok(())
}

fn detect_cycle(
    node: Uuid,
    adjacency: &BTreeMap<Uuid, BTreeSet<Uuid>>,
    visiting: &mut BTreeSet<Uuid>,
    visited: &mut BTreeSet<Uuid>,
) -> Result<(), SnapshotResolutionError> {
    if visited.contains(&node) {
        return Ok(());
    }
    if !visiting.insert(node) {
        return Err(SnapshotResolutionError::ComponentCycle(node));
    }
    for child in adjacency.get(&node).into_iter().flatten() {
        detect_cycle(*child, adjacency, visiting, visited)?;
    }
    visiting.remove(&node);
    visited.insert(node);
    Ok(())
}

fn runnable_parts(reference: &RunnableRef) -> (RunnableKind, &ComponentSourceRef) {
    match reference {
        RunnableRef::Agent(source) => (RunnableKind::Agent, source),
        RunnableRef::Workflow(source) => (RunnableKind::Workflow, source),
        RunnableRef::Team(source) => (RunnableKind::Team, source),
    }
}

fn lock_runnable(
    project: &StudioProjectDocument,
    revision: u64,
    reference: &RunnableRef,
    checksum: &Sha256Digest,
    path: &str,
) -> Result<LockedRunnableRef, SnapshotResolutionError> {
    let (runnable_kind, source) = runnable_parts(reference);
    let (component_id, origin) = match source {
        ComponentSourceRef::Local { component_id } => (
            *component_id,
            LockedComponentOrigin::Local {
                project_id: project.project_id,
                revision,
            },
        ),
        ComponentSourceRef::Package { .. } => {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                path.into(),
            ));
        }
    };
    Ok(LockedRunnableRef {
        runnable_kind,
        component_id,
        origin,
        source_checksum: checksum.clone(),
        schema_version: project.schema_version,
        adk_version: semver::Version::new(2, 0, 0),
    })
}

type BindingMap = BTreeMap<(BindingKind, String), ResolvedBindingRequirement>;

fn merge_binding(
    bindings: &mut BindingMap,
    kind: BindingKind,
    key: String,
    requirement: JsonValue,
    consumer: String,
) -> Result<(), SnapshotResolutionError> {
    let map_key = (kind, key.clone());
    if let Some(existing) = bindings.get_mut(&map_key) {
        if existing.requirement != requirement {
            let mut consumers = existing.consumers.clone();
            consumers.insert(consumer);
            return Err(SnapshotResolutionError::BindingConflict {
                kind,
                key,
                consumers,
            });
        }
        existing.consumers.insert(consumer);
    } else {
        bindings.insert(
            map_key,
            ResolvedBindingRequirement {
                kind,
                key,
                requirement,
                consumers: BTreeSet::from([consumer]),
            },
        );
    }
    Ok(())
}

struct QueuedRef {
    from: Option<Uuid>,
    reference: RunnableRef,
    role: DependencyRole,
    path: String,
}

struct Resolver<'a> {
    project: &'a StudioProjectDocument,
    /// Executable checksum of `project`, computed once: every lock pins it,
    /// and recomputing it per reference made resolution quadratic in size.
    project_checksum: Sha256Digest,
    revision: u64,
    queue: VecDeque<QueuedRef>,
    visited: BTreeSet<(RunnableKind, Uuid)>,
    agents: BTreeSet<Uuid>,
    workflows: BTreeSet<Uuid>,
    teams: BTreeSet<Uuid>,
    tools: BTreeSet<Uuid>,
    toolsets: BTreeSet<Uuid>,
    skills: BTreeSet<Uuid>,
    guardrails: BTreeSet<Uuid>,
    retrieval: BTreeSet<Uuid>,
    extensions: BTreeSet<Uuid>,
    services: BTreeSet<StableKey>,
    credentials: BTreeSet<StableKey>,
    components: BTreeMap<Uuid, LockedRunnableRef>,
    edges: Vec<LockedDependencyEdge>,
    bindings: BindingMap,
    capabilities: BTreeSet<String>,
}

impl<'a> Resolver<'a> {
    fn new(
        project: &'a StudioProjectDocument,
        revision: u64,
    ) -> Result<Self, SnapshotResolutionError> {
        Ok(Self {
            project,
            project_checksum: executable_checksum(project)?,
            revision,
            queue: VecDeque::new(),
            visited: BTreeSet::new(),
            agents: BTreeSet::new(),
            workflows: BTreeSet::new(),
            teams: BTreeSet::new(),
            tools: BTreeSet::new(),
            toolsets: BTreeSet::new(),
            skills: BTreeSet::new(),
            guardrails: BTreeSet::new(),
            retrieval: BTreeSet::new(),
            extensions: BTreeSet::new(),
            services: BTreeSet::new(),
            credentials: BTreeSet::new(),
            components: BTreeMap::new(),
            edges: Vec::new(),
            bindings: BTreeMap::new(),
            capabilities: BTreeSet::new(),
        })
    }

    fn enqueue(
        &mut self,
        from: Option<Uuid>,
        reference: &RunnableRef,
        role: DependencyRole,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        // Resolve package/local shape now so unsupported package references fail
        // at their authored path, then lock the edge during the graph walk.
        let _ = lock_runnable(
            self.project,
            self.revision,
            reference,
            &self.project_checksum,
            &path,
        )?;
        self.queue.push_back(QueuedRef {
            from,
            reference: reference.clone(),
            role,
            path,
        });
        Ok(())
    }

    fn walk(&mut self) -> Result<(), SnapshotResolutionError> {
        while let Some(item) = self.queue.pop_front() {
            let (kind, source) = runnable_parts(&item.reference);
            let ComponentSourceRef::Local { component_id } = source else {
                return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                    item.path,
                ));
            };
            let locked = lock_runnable(
                self.project,
                self.revision,
                &item.reference,
                &self.project_checksum,
                &item.path,
            )?;
            self.edges.push(LockedDependencyEdge {
                consumer_path: item.path.clone(),
                role: item.role,
                from: item.from.and_then(|id| self.components.get(&id).cloned()),
                to: locked.clone(),
            });
            if !self.visited.insert((kind, *component_id)) {
                continue;
            }
            self.components.insert(*component_id, locked);
            match kind {
                RunnableKind::Agent => self.visit_agent(*component_id, &item.path)?,
                RunnableKind::Workflow => self.visit_workflow(*component_id, &item.path)?,
                RunnableKind::Team => self.visit_team(*component_id, &item.path)?,
            }
        }
        // Replace edge placeholders and missing `from` values after all locks exist.
        for edge in &mut self.edges {
            edge.to = self
                .components
                .get(&edge.to.component_id)
                .cloned()
                .unwrap_or_else(|| edge.to.clone());
        }
        Ok(())
    }

    fn visit_agent(&mut self, id: Uuid, path: &str) -> Result<(), SnapshotResolutionError> {
        let agent = self.project.agents.get(&id).ok_or_else(|| {
            SnapshotResolutionError::ComponentMissing {
                kind: RunnableKind::Agent,
                component_id: id,
                path: path.into(),
            }
        })?;
        self.agents.insert(id);
        self.capabilities
            .insert(format!("agent.{}", agent_kind_key(agent.spec.kind())));
        if let Some(skill) = agent.skills.skills.first() {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                format!("{path}.skills.{skill}"),
            ));
        }
        self.reject_agent_hooks(&agent.hooks, path)?;
        for guard in agent_guardrails(agent) {
            self.guardrails.insert(guard);
            if self
                .project
                .guardrails
                .get(&guard)
                .is_some_and(|definition| {
                    matches!(definition.spec, GuardrailSpec::Extension { .. })
                })
            {
                return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                    format!("{path}.guardrails.{guard}"),
                ));
            }
        }
        for service in &agent.execution_requirements.services {
            self.add_service(service, format!("{path}.execution_requirements.services"))?;
        }
        for credential in &agent.execution_requirements.credentials {
            self.add_credential(
                credential,
                format!("{path}.execution_requirements.credentials"),
            )?;
        }
        self.capabilities.extend(
            agent
                .execution_requirements
                .capabilities
                .iter()
                .map(ToString::to_string),
        );
        match &agent.spec {
            AgentSpec::Llm(spec) => self.visit_model_core(id, &spec.core, path)?,
            AgentSpec::CodeAct(spec) => {
                self.visit_model_core(id, &spec.core, path)?;
                self.add_sandbox(&spec.code_runtime.sandbox, format!("{path}.code_runtime"))?;
            }
            AgentSpec::Realtime(spec) => {
                reject_prompt(&spec.prompt, &format!("{path}.prompt"))?;
                self.add_model(
                    &spec.model.provider,
                    &spec.model.model,
                    spec.model.credential.as_ref(),
                    format!("{path}.model"),
                )?;
                for tool in &spec.tools {
                    self.visit_tool(tool.tool_id, &format!("{path}.tools.{}", tool.tool_id))?;
                }
                for toolset in &spec.toolsets {
                    self.visit_toolset(
                        toolset.toolset_id,
                        &format!("{path}.toolsets.{}", toolset.toolset_id),
                    )?;
                }
                for (index, child) in spec.delegates.iter().enumerate() {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.delegates.{index}"),
                    )?;
                }
                self.capabilities.insert("realtime".into());
            }
            AgentSpec::Sequential(spec) => {
                for (i, child) in spec.members.iter().enumerate() {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.members.{i}"),
                    )?;
                }
            }
            AgentSpec::Parallel(spec) => {
                for (i, child) in spec.members.iter().enumerate() {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.members.{i}"),
                    )?;
                }
            }
            AgentSpec::Loop(spec) => {
                for (i, child) in spec.members.iter().enumerate() {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.members.{i}"),
                    )?;
                }
            }
            AgentSpec::Conditional(spec) => {
                reject_condition(&spec.condition, &format!("{path}.condition"))?;
                self.enqueue(
                    Some(id),
                    &spec.if_true,
                    DependencyRole::HandoffTarget,
                    format!("{path}.if_true"),
                )?;
                if let Some(child) = &spec.if_false {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.if_false"),
                    )?;
                }
            }
            AgentSpec::LlmConditional(spec) => {
                reject_instruction(&spec.instruction, &format!("{path}.instruction"))?;
                self.add_model(
                    &spec.model.provider,
                    &spec.model.model,
                    spec.model.credential.as_ref(),
                    format!("{path}.model"),
                )?;
                for (route, child) in &spec.routes {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.routes.{route}"),
                    )?;
                }
                if let Some(child) = &spec.default_route {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.default_route"),
                    )?;
                }
            }
            AgentSpec::Custom(spec) => {
                for (i, child) in spec.sub_agents.iter().enumerate() {
                    self.enqueue(
                        Some(id),
                        child,
                        DependencyRole::HandoffTarget,
                        format!("{path}.sub_agents.{i}"),
                    )?;
                }
            }
            AgentSpec::Remote(spec) => {
                if let Some(auth) = &spec.auth {
                    self.add_credential(&auth.key, format!("{path}.auth"))?;
                }
                self.add_network(&spec.endpoint, format!("{path}.endpoint"))?;
            }
        }
        Ok(())
    }

    fn visit_model_core(
        &mut self,
        owner: Uuid,
        core: &ModelAgentCore,
        path: &str,
    ) -> Result<(), SnapshotResolutionError> {
        reject_prompt(&core.prompt, &format!("{path}.prompt"))?;
        if !core.plugins.is_empty() {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                format!("{path}.plugins.0"),
            ));
        }
        self.add_model(
            &core.model.provider,
            &core.model.model,
            core.model.credential.as_ref(),
            format!("{path}.model"),
        )?;
        for tool in &core.tools {
            self.visit_tool(tool.tool_id, &format!("{path}.tools.{}", tool.tool_id))?;
        }
        for toolset in &core.toolsets {
            self.visit_toolset(
                toolset.toolset_id,
                &format!("{path}.toolsets.{}", toolset.toolset_id),
            )?;
        }
        for (index, child) in core.delegates.iter().enumerate() {
            self.enqueue(
                Some(owner),
                child,
                DependencyRole::HandoffTarget,
                format!("{path}.delegates.{index}"),
            )?;
        }
        Ok(())
    }

    fn visit_workflow(&mut self, id: Uuid, path: &str) -> Result<(), SnapshotResolutionError> {
        let workflow = self.project.workflows.get(&id).ok_or_else(|| {
            SnapshotResolutionError::ComponentMissing {
                kind: RunnableKind::Workflow,
                component_id: id,
                path: path.into(),
            }
        })?;
        self.workflows.insert(id);
        self.reject_workflow_hooks(&workflow.hooks, path)?;
        self.capabilities.insert(match &workflow.spec {
            WorkflowSpec::Declarative(_) => "workflow.declarative".into(),
            WorkflowSpec::Functional(_) => "workflow.functional".into(),
        });
        for service in &workflow.execution_requirements.services {
            self.add_service(service, format!("{path}.execution_requirements.services"))?;
        }
        for credential in &workflow.execution_requirements.credentials {
            self.add_credential(
                credential,
                format!("{path}.execution_requirements.credentials"),
            )?;
        }
        self.capabilities.extend(
            workflow
                .execution_requirements
                .capabilities
                .iter()
                .map(ToString::to_string),
        );
        if let WorkflowSpec::Declarative(graph) = &workflow.spec {
            for (channel, definition) in &graph.state.channels {
                if matches!(definition.reducer, StateReducer::Extension { .. }) {
                    return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                        format!("{path}.state.channels.{channel}.reducer"),
                    ));
                }
            }
            if graph.checkpointing.enabled
                && let Some(service) = &graph.checkpointing.service
            {
                self.add_service(service, format!("{path}.checkpointing.service"))?;
            }
            for (node_id, node) in &graph.nodes {
                let node_path = format!("{path}.nodes.{node_id}");
                if node.graph_policy.error_handler.is_some()
                    || node
                        .graph_policy
                        .fan_in
                        .as_ref()
                        .is_some_and(|fan_in| matches!(fan_in.mode, FanInMode::Extension { .. }))
                {
                    return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                        format!("{node_path}.graph_policy"),
                    ));
                }
                match &node.spec {
                    WorkflowNodeSpec::Agent(spec) => self.enqueue(
                        Some(id),
                        &spec.agent,
                        DependencyRole::WorkflowNode,
                        node_path,
                    )?,
                    WorkflowNodeSpec::Team(spec) => self.enqueue(
                        Some(id),
                        &spec.team,
                        DependencyRole::WorkflowNode,
                        node_path,
                    )?,
                    WorkflowNodeSpec::Subgraph(spec) => self.enqueue(
                        Some(id),
                        &spec.workflow,
                        DependencyRole::Subgraph,
                        node_path,
                    )?,
                    WorkflowNodeSpec::Action(action) => {
                        self.capabilities
                            .insert(format!("workflow.action.{}", action_kind_key(action)));
                        let config = action_config(action);
                        reject_action_extensions(config, &node_path)?;
                        for credential in config.credentials.values() {
                            self.add_credential(
                                &credential.key,
                                format!("{node_path}.credentials"),
                            )?;
                        }
                    }
                    WorkflowNodeSpec::Function(_) => {
                        return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                            format!("{node_path}.extension"),
                        ));
                    }
                    WorkflowNodeSpec::Passthrough => {}
                }
            }
            for (index, edge) in graph.edges.iter().enumerate() {
                if let WorkflowEdge::Conditional {
                    router: RouterSpec::Extension { .. },
                    ..
                } = edge
                {
                    return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                        format!("{path}.edges.{index}.router"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn visit_team(&mut self, id: Uuid, path: &str) -> Result<(), SnapshotResolutionError> {
        let team = self.project.teams.get(&id).ok_or_else(|| {
            SnapshotResolutionError::ComponentMissing {
                kind: RunnableKind::Team,
                component_id: id,
                path: path.into(),
            }
        })?;
        self.teams.insert(id);
        self.capabilities.insert("team.execution".into());
        self.capabilities.insert(
            match team.topology {
                TeamTopologyDefinition::Supervisor { .. } => "team.topology.supervisor",
                TeamTopologyDefinition::Sequential { .. } => "team.topology.sequential",
                TeamTopologyDefinition::Parallel { .. } => "team.topology.parallel",
                TeamTopologyDefinition::Router { .. } => "team.topology.router",
                TeamTopologyDefinition::Graph { .. } => "team.topology.graph",
            }
            .into(),
        );
        self.capabilities
            .extend(team.policy.capabilities.iter().map(ToString::to_string));
        for guard in &team.guardrails {
            self.guardrails.insert(guard.guardrail_id);
        }
        for (name, policy) in [
            ("artifact_merge", &team.policy.artifact_merge),
            ("state_merge", &team.policy.state_merge),
        ] {
            if matches!(policy, MergePolicy::Extension { .. }) {
                return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                    format!("{path}.policy.{name}"),
                ));
            }
        }
        for (member_id, member) in &team.members {
            self.enqueue(
                Some(id),
                &member.runnable,
                DependencyRole::TeamMember,
                format!("{path}.members.{member_id}"),
            )?;
        }
        Ok(())
    }

    fn visit_tool(&mut self, id: Uuid, path: &str) -> Result<(), SnapshotResolutionError> {
        if !self.tools.insert(id) {
            return Ok(());
        }
        let tool = self.project.tools.get(&id).ok_or_else(|| {
            SnapshotResolutionError::InvalidReachableDocument(format!(
                "tool `{id}` referenced at {path} does not exist"
            ))
        })?;
        self.capabilities.insert("tool.execution".into());
        for credential in &tool.credential_requirements {
            self.add_credential(&credential.key, format!("{path}.credential_requirements"))?;
        }
        match &tool.spec {
            ToolSpec::AgentTool { runnable }
            | ToolSpec::WorkflowTool {
                workflow: runnable, ..
            } => self.enqueue(
                None,
                runnable,
                DependencyRole::DelegatedTool,
                format!("{path}.runnable"),
            )?,
            ToolSpec::Extension { .. } => {
                return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                    format!("{path}.extension"),
                ));
            }
            ToolSpec::Builtin { .. } => {}
        }
        Ok(())
    }

    fn visit_toolset(&mut self, id: Uuid, path: &str) -> Result<(), SnapshotResolutionError> {
        if !self.toolsets.insert(id) {
            return Ok(());
        }
        let toolset = self.project.toolsets.get(&id).ok_or_else(|| {
            SnapshotResolutionError::InvalidReachableDocument(format!(
                "toolset `{id}` referenced at {path} does not exist"
            ))
        })?;
        self.capabilities.insert("toolset.resolution".into());
        match &toolset.spec {
            ToolsetSpec::Static { tools } => {
                for tool in tools {
                    self.visit_tool(tool.tool_id, &format!("{path}.tools.{}", tool.tool_id))?;
                }
            }
            ToolsetSpec::Mcp {
                command,
                credentials,
                ..
            } => {
                merge_binding(
                    &mut self.bindings,
                    BindingKind::Mcp,
                    toolset.key.to_string(),
                    serde_json::json!({"command": command}),
                    path.into(),
                )?;
                for credential in credentials {
                    self.add_credential(&credential.key, format!("{path}.credentials"))?;
                }
            }
            ToolsetSpec::McpRemote { url, headers } => {
                merge_binding(
                    &mut self.bindings,
                    BindingKind::Mcp,
                    toolset.key.to_string(),
                    serde_json::json!({"url": url}),
                    path.into(),
                )?;
                for header in headers {
                    self.add_credential(&header.credential.key, format!("{path}.headers"))?;
                }
            }
            ToolsetSpec::Extension { .. } => {
                return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                    format!("{path}.extension"),
                ));
            }
            // A built-in toolset is code the target links: nothing to bind.
            ToolsetSpec::Builtin { adapter, .. } => {
                self.capabilities.insert(format!("toolset.builtin.{adapter}"));
            }
        }
        Ok(())
    }

    fn add_model(
        &mut self,
        provider: &StableKey,
        model: &str,
        credential: Option<&CredentialRequirementRef>,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        self.capabilities.insert(format!("model.{provider}"));
        merge_binding(
            &mut self.bindings,
            BindingKind::Model,
            format!("{provider}:{model}"),
            serde_json::json!({"provider": provider, "model": model}),
            path.clone(),
        )?;
        if let Some(credential) = credential {
            self.add_credential(&credential.key, format!("{path}.credential"))?;
        }
        Ok(())
    }

    fn add_credential(
        &mut self,
        key: &StableKey,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        let requirement = self
            .project
            .credential_requirements
            .get(key)
            .ok_or_else(|| SnapshotResolutionError::BindingMissing {
                kind: BindingKind::Credential,
                key: key.to_string(),
                path: path.clone(),
            })?;
        self.credentials.insert(key.clone());
        merge_binding(
            &mut self.bindings,
            BindingKind::Credential,
            key.to_string(),
            serde_json::to_value(requirement).expect("credential serializes"),
            path,
        )
    }

    fn add_service(
        &mut self,
        key: &StableKey,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        if self.services.contains(key) {
            return Ok(());
        }
        let requirement = self.project.service_requirements.get(key).ok_or_else(|| {
            SnapshotResolutionError::BindingMissing {
                kind: BindingKind::Service,
                key: key.to_string(),
                path: path.clone(),
            }
        })?;
        let requirement = requirement.clone();
        self.services.insert(key.clone());
        merge_binding(
            &mut self.bindings,
            BindingKind::Service,
            key.to_string(),
            serde_json::to_value(&requirement).expect("service serializes"),
            path,
        )?;
        if let ServiceRequirement::Retrieval { pipeline_id } = requirement {
            self.visit_retrieval(pipeline_id)?;
        }
        Ok(())
    }

    fn add_network(
        &mut self,
        endpoint: &EndpointRequirement,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        merge_binding(
            &mut self.bindings,
            BindingKind::Network,
            endpoint.url.clone(),
            serde_json::to_value(endpoint).expect("endpoint serializes"),
            path,
        )
    }

    fn add_sandbox(
        &mut self,
        sandbox: &SandboxRequirement,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        merge_binding(
            &mut self.bindings,
            BindingKind::Sandbox,
            sandbox.runtime.to_string(),
            serde_json::to_value(sandbox).expect("sandbox serializes"),
            path,
        )
    }

    fn collect_entrypoint_bindings(
        &mut self,
        entrypoint: &EntrypointDefinition,
        path: String,
    ) -> Result<(), SnapshotResolutionError> {
        if entrypoint.interface.validation.coercion_adapter.is_some() {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                format!("{path}.interface.validation.coercion_adapter"),
            ));
        }
        for activation in &entrypoint.activations {
            if let ActivationKind::Webhook(webhook) = &activation.kind
                && let Some(credential) = &webhook.verification
            {
                self.add_credential(
                    &credential.key,
                    format!("{path}.activations.{}.verification", activation.id),
                )?;
            }
        }
        if entrypoint.session.lifecycle != SessionLifecycle::Stateless {
            self.capabilities.insert("sessions".into());
        }
        if entrypoint.session.checkpoint_required {
            self.capabilities.insert("checkpointing".into());
        }
        if entrypoint.session.interrupt_required {
            self.capabilities.insert("interrupts".into());
        }
        if entrypoint.session.resume_required {
            self.capabilities.insert("resume".into());
        }
        Ok(())
    }

    fn visit_retrieval(&mut self, pipeline_id: Uuid) -> Result<(), SnapshotResolutionError> {
        if !self.retrieval.insert(pipeline_id) {
            return Ok(());
        }
        let pipeline = self
            .project
            .retrieval_pipelines
            .get(&pipeline_id)
            .cloned()
            .ok_or_else(|| {
                SnapshotResolutionError::InvalidReachableDocument(format!(
                    "retrieval pipeline `{pipeline_id}` does not exist"
                ))
            })?;
        self.add_service(
            &pipeline.index_service,
            format!("retrieval_pipelines.{pipeline_id}.index_service"),
        )?;
        self.add_model(
            &pipeline.embedding_model.provider,
            &pipeline.embedding_model.model,
            pipeline.embedding_model.credential.as_ref(),
            format!("retrieval_pipelines.{pipeline_id}.embedding_model"),
        )
    }

    fn reject_agent_hooks(
        &self,
        hooks: &AgentHooks,
        path: &str,
    ) -> Result<(), SnapshotResolutionError> {
        let hooks = [
            ("before_agent", hooks.before_agent.as_ref()),
            ("after_agent", hooks.after_agent.as_ref()),
            ("before_model", hooks.before_model.as_ref()),
            ("after_model", hooks.after_model.as_ref()),
            ("before_tool", hooks.before_tool.as_ref()),
            ("after_tool", hooks.after_tool.as_ref()),
            ("after_tool_full", hooks.after_tool_full.as_ref()),
            ("on_tool_error", hooks.on_tool_error.as_ref()),
            ("on_audio", hooks.on_audio.as_ref()),
            ("on_transcript", hooks.on_transcript.as_ref()),
            ("on_speech_start", hooks.on_speech_start.as_ref()),
            ("on_speech_stop", hooks.on_speech_stop.as_ref()),
        ];
        if let Some((name, _)) = hooks.into_iter().find(|(_, value)| value.is_some()) {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                format!("{path}.hooks.{name}"),
            ));
        }
        Ok(())
    }

    fn reject_workflow_hooks(
        &self,
        hooks: &WorkflowHooks,
        path: &str,
    ) -> Result<(), SnapshotResolutionError> {
        let hooks = [
            ("on_start", hooks.on_start.as_ref()),
            ("on_complete", hooks.on_complete.as_ref()),
            ("on_error", hooks.on_error.as_ref()),
            ("on_interrupt", hooks.on_interrupt.as_ref()),
        ];
        if let Some((name, _)) = hooks.into_iter().find(|(_, value)| value.is_some()) {
            return Err(SnapshotResolutionError::PackageResolutionUnavailable(
                format!("{path}.hooks.{name}"),
            ));
        }
        Ok(())
    }

    fn pruned_source(&self, selected: &BTreeSet<Uuid>) -> StudioProjectDocument {
        let mut source = self.project.clone();
        source.agents.retain(|id, _| self.agents.contains(id));
        source.workflows.retain(|id, _| self.workflows.contains(id));
        source.teams.retain(|id, _| self.teams.contains(id));
        source.tools.retain(|id, _| self.tools.contains(id));
        source.toolsets.retain(|id, _| self.toolsets.contains(id));
        source.skills.retain(|id, _| self.skills.contains(id));
        source
            .guardrails
            .retain(|id, _| self.guardrails.contains(id));
        source
            .retrieval_pipelines
            .retain(|id, _| self.retrieval.contains(id));
        source
            .extensions
            .retain(|id, _| self.extensions.contains(id));
        source
            .service_requirements
            .retain(|key, _| self.services.contains(key));
        source
            .credential_requirements
            .retain(|key, _| self.credentials.contains(key));
        source.entrypoints.retain(|id, _| selected.contains(id));
        source.evaluation_suites.clear();
        source
    }
}

fn agent_guardrails(agent: &AgentDefinition) -> BTreeSet<Uuid> {
    let mut ids = BTreeSet::new();
    let core = match &agent.spec {
        AgentSpec::Llm(spec) => Some(&spec.core),
        AgentSpec::CodeAct(spec) => Some(&spec.core),
        _ => None,
    };
    if let Some(core) = core {
        ids.extend(
            core.guardrails
                .input
                .iter()
                .chain(core.guardrails.output.iter())
                .map(|value| value.guardrail_id),
        );
    }
    ids
}

fn agent_kind_key(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Llm => "llm",
        AgentKind::CodeAct => "code_act",
        AgentKind::Realtime => "realtime",
        AgentKind::Sequential => "sequential",
        AgentKind::Parallel => "parallel",
        AgentKind::Loop => "loop",
        AgentKind::Conditional => "conditional",
        AgentKind::LlmConditional => "llm_conditional",
        AgentKind::Custom => "custom",
        AgentKind::Remote => "remote",
    }
}

fn action_config(action: &ActionSpec) -> &ActionConfig {
    match action {
        ActionSpec::Trigger(config)
        | ActionSpec::Http(config)
        | ActionSpec::Set(config)
        | ActionSpec::Transform(config)
        | ActionSpec::Switch(config)
        | ActionSpec::Loop(config)
        | ActionSpec::Merge(config)
        | ActionSpec::Wait(config)
        | ActionSpec::Code(config)
        | ActionSpec::Database(config)
        | ActionSpec::Email(config)
        | ActionSpec::Notification(config)
        | ActionSpec::Rss(config)
        | ActionSpec::File(config) => config,
    }
}

fn action_kind_key(action: &ActionSpec) -> &'static str {
    match action {
        ActionSpec::Trigger(_) => "trigger",
        ActionSpec::Http(_) => "http",
        ActionSpec::Set(_) => "set",
        ActionSpec::Transform(_) => "transform",
        ActionSpec::Switch(_) => "switch",
        ActionSpec::Loop(_) => "loop",
        ActionSpec::Merge(_) => "merge",
        ActionSpec::Wait(_) => "wait",
        ActionSpec::Code(_) => "code",
        ActionSpec::Database(_) => "database",
        ActionSpec::Email(_) => "email",
        ActionSpec::Notification(_) => "notification",
        ActionSpec::Rss(_) => "rss",
        ActionSpec::File(_) => "file",
    }
}

fn reject_prompt(prompt: &PromptPolicy, path: &str) -> Result<(), SnapshotResolutionError> {
    reject_instruction(&prompt.instruction, &format!("{path}.instruction"))?;
    if let Some(instruction) = &prompt.global_instruction {
        reject_instruction(instruction, &format!("{path}.global_instruction"))?;
    }
    Ok(())
}

fn reject_instruction(
    instruction: &InstructionBinding,
    path: &str,
) -> Result<(), SnapshotResolutionError> {
    if matches!(instruction, InstructionBinding::Extension(_)) {
        return Err(SnapshotResolutionError::PackageResolutionUnavailable(
            path.into(),
        ));
    }
    Ok(())
}

fn reject_condition(condition: &ConditionSpec, path: &str) -> Result<(), SnapshotResolutionError> {
    if matches!(condition, ConditionSpec::Extension { .. }) {
        return Err(SnapshotResolutionError::PackageResolutionUnavailable(
            path.into(),
        ));
    }
    Ok(())
}

fn reject_action_extensions(
    config: &ActionConfig,
    path: &str,
) -> Result<(), SnapshotResolutionError> {
    if let Some(condition) = &config.condition {
        reject_condition(condition, &format!("{path}.condition"))?;
    }
    let hooks = [
        ("on_start", config.hooks.on_start.as_ref()),
        ("on_complete", config.hooks.on_complete.as_ref()),
        ("on_error", config.hooks.on_error.as_ref()),
    ];
    if let Some((name, _)) = hooks.into_iter().find(|(_, value)| value.is_some()) {
        return Err(SnapshotResolutionError::PackageResolutionUnavailable(
            format!("{path}.hooks.{name}"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn llm_bundle() -> (StudioProjectBundle, Uuid, Uuid) {
        let project_id = Uuid::from_u128(1);
        let agent_id = Uuid::from_u128(2);
        let entrypoint_id = Uuid::from_u128(3);
        let mut bundle = CanonicalAuthoringProject::blank(project_id, "snapshot");
        CanonicalAuthoringProject {
            schema_version: "1.0".into(),
            project_id,
            name: "snapshot".into(),
            description: String::new(),
            agents: vec![
                AuthoringLlmAgent {
                    id: agent_id,
                    name: "Assistant".into(),
                    description: String::new(),
                    provider: "openai".into(),
                    model: "gpt-5-mini".into(),
                    instruction: "Help.".into(),
                    temperature: None,
                    max_output_tokens: Some(512),
                    x: 10.0,
                    y: 20.0,
                }
                .into(),
            ],
            entrypoints: vec![AuthoringManualEntrypoint {
                id: entrypoint_id,
                activation_id: Uuid::from_u128(4),
                key: "chat".into(),
                name: "Chat".into(),
                mode: AuthoringManualMode::Conversation,
                agent_id: Some(agent_id),
                workflow_id: None,
                team_id: None,
                starters: None,
            }],
            toolsets: vec![],
            tests: None,
            workflows: Vec::new(),
            teams: Vec::new(),
        }
        .apply_to(&mut bundle)
        .unwrap();
        (bundle, agent_id, entrypoint_id)
    }

    fn packaged_consumer(
        supported_roles: BTreeSet<DependencyRole>,
    ) -> (StudioProjectBundle, Uuid, ComponentPackage, Uuid, Uuid) {
        let (source, agent_id, source_entrypoint_id) = llm_bundle();
        let package_id = Uuid::from_u128(100);
        let release_id = Uuid::from_u128(101);
        let export_id = Uuid::from_u128(102);
        let package = publish_component_package(
            &source.project,
            4,
            PublishComponentPackage {
                package_id,
                release_id,
                version: semver::Version::new(1, 0, 0),
                name: "Shared assistant".into(),
                description: String::new(),
                exports: vec![ComponentExport {
                    id: export_id,
                    key: StableKey::new("assistant").unwrap(),
                    name: "Assistant".into(),
                    runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                        component_id: agent_id,
                    }),
                    supported_roles,
                }],
                tool_exports: Vec::new(),
                service_exports: Vec::new(),
                publisher: "test".into(),
                created_at: "2026-08-23T00:00:00Z".into(),
                signature: None,
            },
        )
        .unwrap();
        let consumer_id = Uuid::from_u128(110);
        let consumer_entrypoint_id = Uuid::from_u128(111);
        let mut consumer = CanonicalAuthoringProject::blank(consumer_id, "consumer");
        let mut entrypoint = source.project.entrypoints[&source_entrypoint_id].clone();
        entrypoint.id = consumer_entrypoint_id;
        entrypoint.runnable = RunnableRef::Agent(ComponentSourceRef::Package {
            package_id,
            version: semver::Version::new(1, 0, 0),
            export_id,
        });
        for activation in &mut entrypoint.activations {
            activation.id = Uuid::now_v7();
        }
        consumer
            .project
            .entrypoints
            .insert(consumer_entrypoint_id, entrypoint);
        (
            consumer,
            consumer_entrypoint_id,
            package,
            agent_id,
            export_id,
        )
    }

    #[test]
    fn selected_entrypoint_resolves_to_self_contained_content() {
        let (bundle, agent_id, entrypoint_id) = llm_bundle();
        let snapshot = resolve_execution_snapshot(
            &bundle.project,
            7,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        assert_eq!(snapshot.project_revision, 7);
        assert_eq!(
            snapshot.source.agents.keys().copied().collect::<Vec<_>>(),
            vec![agent_id]
        );
        assert_eq!(
            snapshot.entrypoints[&entrypoint_id].root.component_id,
            agent_id
        );
        assert_eq!(snapshot.entrypoints[&entrypoint_id].bindings.len(), 2);
        assert_eq!(snapshot.dependency_lock.edges.len(), 1);
        assert!(matches!(
            snapshot.entrypoints[&entrypoint_id].capabilities["agent.llm"],
            CapabilityResolution::Supported
        ));
        assert!(
            snapshot.entrypoints[&entrypoint_id]
                .capabilities
                .values()
                .any(|resolution| matches!(
                    resolution,
                    CapabilityResolution::RequiresBinding { .. }
                ))
        );
    }

    #[test]
    fn exact_package_pin_resolves_to_offline_self_contained_snapshot() {
        let (consumer, entrypoint_id, package, agent_id, export_id) =
            packaged_consumer(BTreeSet::from([
                DependencyRole::EntrypointRoot,
                DependencyRole::HandoffTarget,
            ]));
        let snapshot = resolve_execution_snapshot_with_packages(
            &consumer.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
            &[ResolvedComponentPackage {
                package: package.clone(),
                access: ComponentPackageAccess::Allowed,
            }],
        )
        .unwrap();
        assert!(snapshot.source.agents.contains_key(&agent_id));
        assert!(matches!(
            &snapshot.dependency_lock.components[&agent_id].origin,
            LockedComponentOrigin::Package {
                package_id,
                version,
                package_release_id,
                export_id: locked_export,
                package_checksum,
            } if *package_id == package.package_id
                && version == &semver::Version::new(1, 0, 0)
                && *package_release_id == package.release_id
                && *locked_export == export_id
                && package_checksum == &package.package_checksum
        ));
        let encoded = serde_json::to_vec(&snapshot).unwrap();
        let offline: ExecutionSnapshotContent = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(offline.snapshot_checksum, snapshot.snapshot_checksum);
        assert_eq!(
            offline.entrypoints[&entrypoint_id].root.origin,
            snapshot.dependency_lock.components[&agent_id].origin
        );

        let parent_agent_id = Uuid::from_u128(120);
        let parent_package_id = Uuid::from_u128(121);
        let parent_export_id = Uuid::from_u128(122);
        let mut parent = package.clone();
        parent.package_id = parent_package_id;
        parent.release_id = Uuid::from_u128(123);
        parent.name = "Parent package".into();
        let mut parent_agent = parent.content.agents.remove(&agent_id).unwrap();
        parent_agent.id = parent_agent_id;
        let AgentSpec::Llm(spec) = &mut parent_agent.spec else {
            unreachable!()
        };
        spec.core
            .delegates
            .push(RunnableRef::Agent(ComponentSourceRef::Package {
                package_id: package.package_id,
                version: package.version.clone(),
                export_id,
            }));
        parent.content.agents.insert(parent_agent_id, parent_agent);
        let mut parent_lock = parent.dependency_lock.components.remove(&agent_id).unwrap();
        parent_lock.component_id = parent_agent_id;
        parent
            .dependency_lock
            .components
            .insert(parent_agent_id, parent_lock);
        for edge in &mut parent.dependency_lock.edges {
            if edge.to.component_id == agent_id {
                edge.to.component_id = parent_agent_id;
            }
            if let Some(from) = &mut edge.from
                && from.component_id == agent_id
            {
                from.component_id = parent_agent_id;
            }
        }
        parent.exports.clear();
        parent.exports.insert(
            parent_export_id,
            ComponentExport {
                id: parent_export_id,
                key: StableKey::new("parent").unwrap(),
                name: "Parent".into(),
                runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: parent_agent_id,
                }),
                supported_roles: BTreeSet::from([DependencyRole::EntrypointRoot]),
            },
        );
        parent
            .transitive_packages
            .insert(ComponentPackageDependency {
                package_id: package.package_id,
                version: package.version.clone(),
                release_id: package.release_id,
                checksum: package.package_checksum.clone(),
            });
        parent.content_checksum = executable_checksum(&parent.content).unwrap();
        parent.package_checksum = package_checksum(&parent).unwrap();
        parent.verify().unwrap();
        let mut transitive_consumer = consumer.clone();
        transitive_consumer
            .project
            .entrypoints
            .get_mut(&entrypoint_id)
            .unwrap()
            .runnable = RunnableRef::Agent(ComponentSourceRef::Package {
            package_id: parent.package_id,
            version: parent.version.clone(),
            export_id: parent_export_id,
        });
        let transitive = resolve_execution_snapshot_with_packages(
            &transitive_consumer.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
            &[
                ResolvedComponentPackage {
                    package: parent,
                    access: ComponentPackageAccess::Allowed,
                },
                ResolvedComponentPackage {
                    package: package.clone(),
                    access: ComponentPackageAccess::Allowed,
                },
            ],
        )
        .unwrap();
        assert_eq!(transitive.source.agents.len(), 2);
        assert!(matches!(
            transitive.dependency_lock.components[&agent_id].origin,
            LockedComponentOrigin::Package { package_id, .. }
                if package_id == package.package_id
        ));

        let mut newer = package.clone();
        newer.release_id = Uuid::from_u128(103);
        newer.version = semver::Version::new(2, 0, 0);
        newer.content.agents.get_mut(&agent_id).unwrap().name = "Version two".into();
        newer.content_checksum = executable_checksum(&newer.content).unwrap();
        newer.package_checksum = package_checksum(&newer).unwrap();
        newer.verify().unwrap();
        let still_v1 = resolve_execution_snapshot_with_packages(
            &consumer.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
            &[
                ResolvedComponentPackage {
                    package,
                    access: ComponentPackageAccess::Allowed,
                },
                ResolvedComponentPackage {
                    package: newer,
                    access: ComponentPackageAccess::Allowed,
                },
            ],
        )
        .unwrap();
        assert_eq!(still_v1.source.agents[&agent_id].name, "Assistant");
    }

    #[test]
    fn package_access_role_checksum_dependency_and_cycles_fail_closed() {
        let (consumer, entrypoint_id, package, agent_id, _) =
            packaged_consumer(BTreeSet::from([DependencyRole::HandoffTarget]));
        let options = SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids: BTreeSet::from([entrypoint_id]),
        };
        assert!(matches!(
            resolve_execution_snapshot_with_packages(
                &consumer.project,
                1,
                options.clone(),
                &[ResolvedComponentPackage {
                    package: package.clone(),
                    access: ComponentPackageAccess::Allowed,
                }],
            ),
            Err(SnapshotResolutionError::PackageRoleIncompatible { .. })
        ));
        assert!(matches!(
            resolve_execution_snapshot_with_packages(
                &consumer.project,
                1,
                options.clone(),
                &[ResolvedComponentPackage {
                    package: package.clone(),
                    access: ComponentPackageAccess::Denied("private".into()),
                }],
            ),
            Err(SnapshotResolutionError::PackageAccessDenied { .. })
        ));
        assert!(matches!(
            resolve_execution_snapshot_with_packages(
                &consumer.project,
                1,
                options.clone(),
                &[ResolvedComponentPackage {
                    package: package.clone(),
                    access: ComponentPackageAccess::Revoked("security incident".into()),
                }],
            ),
            Err(SnapshotResolutionError::PackageRevoked { .. })
        ));

        let mut tampered = package.clone();
        tampered.content.agents.get_mut(&agent_id).unwrap().name = "tampered".into();
        assert!(matches!(
            resolve_execution_snapshot_with_packages(
                &consumer.project,
                1,
                options.clone(),
                &[ResolvedComponentPackage {
                    package: tampered,
                    access: ComponentPackageAccess::Allowed,
                }],
            ),
            Err(SnapshotResolutionError::PackageInvalid { .. })
        ));

        let mut bad_dependency = package.clone();
        bad_dependency
            .transitive_packages
            .insert(ComponentPackageDependency {
                package_id: Uuid::from_u128(999),
                version: semver::Version::new(1, 0, 0),
                release_id: Uuid::from_u128(998),
                checksum: Sha256Digest::new("0".repeat(64)).unwrap(),
            });
        bad_dependency.package_checksum = package_checksum(&bad_dependency).unwrap();
        assert!(matches!(
            resolve_execution_snapshot_with_packages(
                &consumer.project,
                1,
                options.clone(),
                &[ResolvedComponentPackage {
                    package: bad_dependency,
                    access: ComponentPackageAccess::Allowed,
                }],
            ),
            Err(SnapshotResolutionError::PackageDependencyMismatch { .. })
        ));

        let mut cyclic = package.clone();
        let AgentSpec::Llm(spec) = &mut cyclic.content.agents.get_mut(&agent_id).unwrap().spec
        else {
            unreachable!()
        };
        let export_id = cyclic.exports.keys().next().copied().unwrap();
        spec.core
            .delegates
            .push(RunnableRef::Agent(ComponentSourceRef::Package {
                package_id: cyclic.package_id,
                version: cyclic.version.clone(),
                export_id,
            }));
        cyclic.content_checksum = executable_checksum(&cyclic.content).unwrap();
        cyclic.package_checksum = package_checksum(&cyclic).unwrap();
        let cycle_result = resolve_execution_snapshot_with_packages(
            &consumer.project,
            1,
            options,
            &[ResolvedComponentPackage {
                package: cyclic,
                access: ComponentPackageAccess::Allowed,
            }],
        );
        let cycle_blocked = match &cycle_result {
            Err(SnapshotResolutionError::ComponentCycle(_)) => true,
            Err(SnapshotResolutionError::InvalidReachableDocument(reason)) => {
                reason.contains("composition_cycle")
            }
            _ => false,
        };
        assert!(cycle_blocked, "{cycle_result:?}");
    }

    #[test]
    fn unreachable_invalid_components_do_not_block_or_add_bindings() {
        let (mut bundle, _agent_id, entrypoint_id) = llm_bundle();
        let unreachable_id = Uuid::from_u128(99);
        let mut unreachable = bundle.project.agents.values().next().unwrap().clone();
        unreachable.id = unreachable_id;
        unreachable.name = "Unreachable".into();
        unreachable
            .execution_requirements
            .credentials
            .insert(StableKey::new("missing_key").unwrap());
        bundle.project.agents.insert(unreachable_id, unreachable);
        let snapshot = resolve_execution_snapshot(
            &bundle.project,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
        )
        .unwrap();
        assert!(!snapshot.source.agents.contains_key(&unreachable_id));
        assert!(
            snapshot.entrypoints[&entrypoint_id]
                .bindings
                .iter()
                .all(|binding| binding.key != "missing_key")
        );
    }

    #[test]
    fn reachable_package_backed_behavior_fails_closed_until_registry_resolution() {
        let (mut bundle, agent_id, entrypoint_id) = llm_bundle();
        let agent = bundle.project.agents.get_mut(&agent_id).unwrap();
        let AgentSpec::Llm(spec) = &mut agent.spec else {
            panic!("fixture is LLM")
        };
        spec.core.prompt.instruction = InstructionBinding::Extension(ExtensionRef {
            package_id: Uuid::from_u128(80),
            version: semver::Version::new(1, 0, 0),
            export: "instruction".into(),
        });
        assert!(matches!(
            resolve_execution_snapshot(
                &bundle.project,
                1,
                SnapshotOptions {
                    target: SnapshotTarget::Native,
                    entrypoint_ids: BTreeSet::from([entrypoint_id]),
                },
            ),
            Err(SnapshotResolutionError::PackageResolutionUnavailable(_))
        ));
    }

    #[test]
    fn conflicting_bindings_keep_both_consumers() {
        let mut bindings = BindingMap::new();
        merge_binding(
            &mut bindings,
            BindingKind::Config,
            "region".into(),
            serde_json::json!("eu"),
            "agents.a".into(),
        )
        .unwrap();
        let error = merge_binding(
            &mut bindings,
            BindingKind::Config,
            "region".into(),
            serde_json::json!("us"),
            "agents.b".into(),
        )
        .unwrap_err();
        match error {
            SnapshotResolutionError::BindingConflict { consumers, .. } => assert_eq!(
                consumers,
                BTreeSet::from(["agents.a".into(), "agents.b".into()])
            ),
            other => panic!("expected conflict, got {other}"),
        }
    }
}
