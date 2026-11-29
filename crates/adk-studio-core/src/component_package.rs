//! Immutable reusable component packages.

use crate::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Current component-package wire format.
pub const COMPONENT_PACKAGE_FORMAT_VERSION: semver::Version = semver::Version::new(1, 0, 0);

/// One public package export selected from a source project revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentExport {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub runnable: RunnableRef,
    pub supported_roles: BTreeSet<DependencyRole>,
}

/// One independently reusable tool export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentToolExport {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub tool_id: Uuid,
}

/// One independently reusable runtime-service requirement export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentServiceExport {
    pub id: Uuid,
    pub key: StableKey,
    pub name: String,
    pub service_key: StableKey,
}

/// Immutable publication provenance. A signature is metadata only until a
/// registry verifies it against an accepted publisher key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentPackageProvenance {
    pub publisher: String,
    pub source_project_id: Uuid,
    pub source_project_revision: u64,
    pub created_at: String,
    pub signature: Option<String>,
}

/// Evidence that a target adapter has actually verified this package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentTargetVerification {
    pub target: SnapshotTarget,
    pub verified: bool,
    pub evidence: Option<String>,
}

/// Exact immutable dependency on another component package.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ComponentPackageDependency {
    pub package_id: Uuid,
    pub version: semver::Version,
    pub release_id: Uuid,
    pub checksum: Sha256Digest,
}

/// Registry policy presented to snapshot resolution for one exact release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "reason", rename_all = "snake_case")]
pub enum ComponentPackageAccess {
    Allowed,
    /// Existing exact pins remain resolvable, but authoring must not offer this
    /// release for new selection.
    Yanked,
    Denied(String),
    Revoked(String),
}

/// One exact registry result. Mutable version ranges never reach the resolver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedComponentPackage {
    pub package: ComponentPackage,
    pub access: ComponentPackageAccess,
}

/// A checksum-locked component release containing only reachable content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentPackage {
    pub format_version: semver::Version,
    pub package_id: Uuid,
    pub release_id: Uuid,
    pub version: semver::Version,
    pub name: String,
    pub description: String,
    pub schema_version: SchemaVersion,
    pub adk_version: semver::Version,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub exports: BTreeMap<Uuid, ComponentExport>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tool_exports: BTreeMap<Uuid, ComponentToolExport>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub service_exports: BTreeMap<Uuid, ComponentServiceExport>,
    pub content: StudioProjectDocument,
    pub dependency_lock: DependencyLock,
    pub transitive_packages: BTreeSet<ComponentPackageDependency>,
    pub required_bindings: Vec<ResolvedBindingRequirement>,
    pub required_capabilities: BTreeSet<String>,
    pub target_verification: Vec<ComponentTargetVerification>,
    pub provenance: ComponentPackageProvenance,
    pub content_checksum: Sha256Digest,
    pub package_checksum: Sha256Digest,
}

/// Request to publish local component roots from one immutable project revision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublishComponentPackage {
    pub package_id: Uuid,
    pub release_id: Uuid,
    pub version: semver::Version,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub exports: Vec<ComponentExport>,
    #[serde(default)]
    pub tool_exports: Vec<ComponentToolExport>,
    #[serde(default)]
    pub service_exports: Vec<ComponentServiceExport>,
    pub publisher: String,
    pub created_at: String,
    pub signature: Option<String>,
}

/// Where an exact package export is attached in an editable consumer project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case")]
pub enum ComponentInstallTarget {
    Entrypoint {
        entrypoint_id: Uuid,
        key: StableKey,
        name: String,
    },
    AgentTool {
        agent_id: Uuid,
    },
    AgentService {
        agent_id: Uuid,
        service_key: StableKey,
    },
    WorkflowService {
        workflow_id: Uuid,
        service_key: StableKey,
    },
}

/// Exact install result persisted as part of the next project revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentInstallReceipt {
    pub package_id: Uuid,
    pub version: semver::Version,
    pub release_id: Uuid,
    pub export_id: Uuid,
    pub target: ComponentInstallTarget,
}

/// Stable publication and package-verification failures.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ComponentPackageError {
    #[error("component_package_format_unsupported: expected major version 1, received {0}")]
    UnsupportedFormat(semver::Version),
    #[error("component_package_export_required: select at least one export")]
    ExportRequired,
    #[error("component_package_export_duplicate: export `{0}` occurs more than once")]
    DuplicateExport(Uuid),
    #[error("component_package_export_not_local: export `{0}` must reference a local component")]
    ExportNotLocal(Uuid),
    #[error("component_package_export_missing: export `{0}` does not resolve to packaged content")]
    ExportMissing(Uuid),
    #[error("component_package_role_required: export `{0}` has no supported roles")]
    RoleRequired(Uuid),
    #[error(
        "component_package_content_checksum_mismatch: expected {expected}, calculated {actual}"
    )]
    ContentChecksumMismatch {
        expected: Sha256Digest,
        actual: Sha256Digest,
    },
    #[error("component_package_checksum_mismatch: expected {expected}, calculated {actual}")]
    PackageChecksumMismatch {
        expected: Sha256Digest,
        actual: Sha256Digest,
    },
    #[error("component_package_snapshot_failed: {0}")]
    Snapshot(String),
    #[error("component_package_serialization_failed: {0}")]
    Serialization(String),
    #[error("component_package_install_target_missing: {0}")]
    InstallTargetMissing(String),
    #[error(
        "component_package_install_kind_mismatch: export `{export_id}` cannot attach to {target}"
    )]
    InstallKindMismatch { export_id: Uuid, target: String },
    #[error("component_package_install_conflict: {0}")]
    InstallConflict(String),
    #[error(
        "component_package_upgrade_no_references: no exact references to `{package_id}` version `{version}` were found"
    )]
    UpgradeNoReferences {
        package_id: Uuid,
        version: semver::Version,
    },
}

impl ComponentPackage {
    /// Verify immutable checksums and every exported root without consulting a
    /// project or registry.
    pub fn verify(&self) -> Result<(), ComponentPackageError> {
        if self.format_version.major != COMPONENT_PACKAGE_FORMAT_VERSION.major {
            return Err(ComponentPackageError::UnsupportedFormat(
                self.format_version.clone(),
            ));
        }
        if self.exports.is_empty()
            && self.tool_exports.is_empty()
            && self.service_exports.is_empty()
        {
            return Err(ComponentPackageError::ExportRequired);
        }
        if !self.content.entrypoints.is_empty() || !self.content.evaluation_suites.is_empty() {
            return Err(ComponentPackageError::Serialization(
                "component_package_content_not_closed: package content cannot expose project entrypoints or evaluation suites".into(),
            ));
        }
        let mut seen_exports = BTreeSet::new();
        for (id, export) in &self.exports {
            if !seen_exports.insert(*id) {
                return Err(ComponentPackageError::DuplicateExport(*id));
            }
            if id != &export.id {
                return Err(ComponentPackageError::ExportMissing(*id));
            }
            if export.supported_roles.is_empty() {
                return Err(ComponentPackageError::RoleRequired(*id));
            }
            let (kind, source) = runnable_parts(&export.runnable);
            let ComponentSourceRef::Local { component_id } = source else {
                return Err(ComponentPackageError::ExportNotLocal(*id));
            };
            if !component_exists(&self.content, kind, *component_id)
                || !self.dependency_lock.components.contains_key(component_id)
            {
                return Err(ComponentPackageError::ExportMissing(*id));
            }
        }
        for (id, export) in &self.tool_exports {
            if !seen_exports.insert(*id) {
                return Err(ComponentPackageError::DuplicateExport(*id));
            }
            if id != &export.id || !self.content.tools.contains_key(&export.tool_id) {
                return Err(ComponentPackageError::ExportMissing(*id));
            }
        }
        for (id, export) in &self.service_exports {
            if !seen_exports.insert(*id) {
                return Err(ComponentPackageError::DuplicateExport(*id));
            }
            if id != &export.id
                || !self
                    .content
                    .service_requirements
                    .contains_key(&export.service_key)
            {
                return Err(ComponentPackageError::ExportMissing(*id));
            }
        }
        let actual_content = executable_checksum(&self.content)
            .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
        if actual_content != self.content_checksum {
            return Err(ComponentPackageError::ContentChecksumMismatch {
                expected: self.content_checksum.clone(),
                actual: actual_content,
            });
        }
        let actual_package = package_checksum(self)?;
        if actual_package != self.package_checksum {
            return Err(ComponentPackageError::PackageChecksumMismatch {
                expected: self.package_checksum.clone(),
                actual: actual_package,
            });
        }
        Ok(())
    }
}

/// Publish selected local runnable roots and precisely their reachable closure.
/// Package references are deliberately rejected until registry-backed
/// transitive resolution supplies their immutable releases.
pub fn publish_component_package(
    project: &StudioProjectDocument,
    project_revision: u64,
    request: PublishComponentPackage,
) -> Result<ComponentPackage, ComponentPackageError> {
    publish_component_package_with_packages(project, project_revision, request, &[])
}

/// Publish selected roots while resolving any exact package references already
/// used by the source revision. Only dependencies reachable from the selected
/// exports are retained and locked.
pub fn publish_component_package_with_packages(
    project: &StudioProjectDocument,
    project_revision: u64,
    request: PublishComponentPackage,
    packages: &[ResolvedComponentPackage],
) -> Result<ComponentPackage, ComponentPackageError> {
    if request.exports.is_empty()
        && request.tool_exports.is_empty()
        && request.service_exports.is_empty()
    {
        return Err(ComponentPackageError::ExportRequired);
    }
    let mut seen = BTreeSet::new();
    let mut authored = project.clone();
    authored.entrypoints.clear();
    authored.evaluation_suites.clear();
    let mut entrypoint_ids = BTreeSet::new();
    let mut wrapper_ids = BTreeSet::new();
    for export in &request.exports {
        if !seen.insert(export.id) {
            return Err(ComponentPackageError::DuplicateExport(export.id));
        }
        if export.supported_roles.is_empty() {
            return Err(ComponentPackageError::RoleRequired(export.id));
        }
        if export.runnable.local_id().is_none() {
            return Err(ComponentPackageError::ExportNotLocal(export.id));
        }
        entrypoint_ids.insert(export.id);
        authored.entrypoints.insert(
            export.id,
            packaging_entrypoint(export.id, export.key.clone(), export.runnable.clone()),
        );
    }
    for export in &request.tool_exports {
        if !seen.insert(export.id) {
            return Err(ComponentPackageError::DuplicateExport(export.id));
        }
        if !project.tools.contains_key(&export.tool_id) {
            return Err(ComponentPackageError::ExportMissing(export.id));
        }
        let wrapper_id = packaging_wrapper_id(&authored, request.release_id, export.id);
        let wrapper = packaging_wrapper(
            wrapper_id,
            Some(ToolRef {
                tool_id: export.tool_id,
                source: None,
            }),
            None,
        )?;
        authored.agents.insert(wrapper_id, wrapper);
        authored.entrypoints.insert(
            export.id,
            packaging_entrypoint(
                export.id,
                export.key.clone(),
                RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: wrapper_id,
                }),
            ),
        );
        wrapper_ids.insert(wrapper_id);
        entrypoint_ids.insert(export.id);
    }
    for export in &request.service_exports {
        if !seen.insert(export.id) {
            return Err(ComponentPackageError::DuplicateExport(export.id));
        }
        if !project
            .service_requirements
            .contains_key(&export.service_key)
        {
            return Err(ComponentPackageError::ExportMissing(export.id));
        }
        let wrapper_id = packaging_wrapper_id(&authored, request.release_id, export.id);
        let wrapper = packaging_wrapper(wrapper_id, None, Some(export.service_key.clone()))?;
        authored.agents.insert(wrapper_id, wrapper);
        authored.entrypoints.insert(
            export.id,
            packaging_entrypoint(
                export.id,
                export.key.clone(),
                RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: wrapper_id,
                }),
            ),
        );
        wrapper_ids.insert(wrapper_id);
        entrypoint_ids.insert(export.id);
    }
    let mut snapshot = resolve_execution_snapshot_with_packages(
        &authored,
        project_revision,
        SnapshotOptions {
            target: SnapshotTarget::Native,
            entrypoint_ids,
        },
        packages,
    )
    .map_err(|error| ComponentPackageError::Snapshot(error.to_string()))?;
    if !wrapper_ids.is_empty() {
        snapshot
            .source
            .agents
            .retain(|id, _| !wrapper_ids.contains(id));
        snapshot
            .dependency_lock
            .components
            .retain(|id, _| !wrapper_ids.contains(id));
        snapshot.dependency_lock.edges.retain(|edge| {
            !wrapper_ids.contains(&edge.to.component_id)
                && edge
                    .from
                    .as_ref()
                    .is_none_or(|from| !wrapper_ids.contains(&from.component_id))
        });
        snapshot.dependency_lock.checksum = dependency_lock_checksum(&snapshot.dependency_lock)?;
    }
    let transitive_packages = snapshot
        .dependency_lock
        .components
        .values()
        .filter_map(|component| match &component.origin {
            LockedComponentOrigin::Package {
                package_id,
                version,
                package_release_id,
                package_checksum,
                ..
            } => Some(ComponentPackageDependency {
                package_id: *package_id,
                version: version.clone(),
                release_id: *package_release_id,
                checksum: package_checksum.clone(),
            }),
            LockedComponentOrigin::Local { .. } => None,
        })
        .chain(snapshot.dependency_lock.resources.values().map(|resource| {
            ComponentPackageDependency {
                package_id: resource.package_id,
                version: resource.version.clone(),
                release_id: resource.package_release_id,
                checksum: resource.package_checksum.clone(),
            }
        }))
        .collect();
    let mut content = snapshot.source;
    content.entrypoints.clear();
    let content_checksum = executable_checksum(&content)
        .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
    let required_bindings = snapshot
        .entrypoints
        .values()
        .flat_map(|entrypoint| entrypoint.bindings.iter().cloned())
        .filter(|binding| {
            !(binding.kind == BindingKind::Model
                && binding.key == "package_internal:closure_resolver")
        })
        .fold(BTreeMap::new(), |mut bindings, binding| {
            bindings
                .entry((binding.kind, binding.key.clone()))
                .and_modify(|current: &mut ResolvedBindingRequirement| {
                    current.consumers.extend(binding.consumers.clone());
                })
                .or_insert(binding);
            bindings
        })
        .into_values()
        .collect();
    let required_capabilities = snapshot
        .entrypoints
        .values()
        .flat_map(|entrypoint| entrypoint.capabilities.keys().cloned())
        .filter(|capability| capability != "model.package_internal")
        .collect();
    let exports = request
        .exports
        .into_iter()
        .map(|export| (export.id, export))
        .collect();
    let tool_exports = request
        .tool_exports
        .into_iter()
        .map(|export| (export.id, export))
        .collect();
    let service_exports = request
        .service_exports
        .into_iter()
        .map(|export| (export.id, export))
        .collect();
    let mut package = ComponentPackage {
        format_version: COMPONENT_PACKAGE_FORMAT_VERSION,
        package_id: request.package_id,
        release_id: request.release_id,
        version: request.version,
        name: request.name,
        description: request.description,
        schema_version: content.schema_version,
        adk_version: snapshot.dependency_lock.adk_version.clone(),
        exports,
        tool_exports,
        service_exports,
        content,
        dependency_lock: snapshot.dependency_lock,
        transitive_packages,
        required_bindings,
        required_capabilities,
        target_verification: vec![ComponentTargetVerification {
            target: SnapshotTarget::Native,
            verified: false,
            evidence: None,
        }],
        provenance: ComponentPackageProvenance {
            publisher: request.publisher,
            source_project_id: project.project_id,
            source_project_revision: project_revision,
            created_at: request.created_at,
            signature: request.signature,
        },
        content_checksum,
        package_checksum: digest(&"pending")?,
    };
    package.package_checksum = package_checksum(&package)?;
    package.verify()?;
    Ok(package)
}

/// Recalculate the immutable package checksum. The checksum field itself is
/// excluded from the signed material.
pub fn package_checksum(package: &ComponentPackage) -> Result<Sha256Digest, ComponentPackageError> {
    #[derive(Serialize)]
    struct ChecksumInput<'a> {
        format_version: &'a semver::Version,
        package_id: Uuid,
        release_id: Uuid,
        version: &'a semver::Version,
        name: &'a str,
        description: &'a str,
        schema_version: SchemaVersion,
        adk_version: &'a semver::Version,
        exports: &'a BTreeMap<Uuid, ComponentExport>,
        tool_exports: &'a BTreeMap<Uuid, ComponentToolExport>,
        service_exports: &'a BTreeMap<Uuid, ComponentServiceExport>,
        content: &'a StudioProjectDocument,
        dependency_lock: &'a DependencyLock,
        transitive_packages: &'a BTreeSet<ComponentPackageDependency>,
        required_bindings: &'a [ResolvedBindingRequirement],
        required_capabilities: &'a BTreeSet<String>,
        target_verification: &'a [ComponentTargetVerification],
        provenance: &'a ComponentPackageProvenance,
        content_checksum: &'a Sha256Digest,
    }
    digest(&ChecksumInput {
        format_version: &package.format_version,
        package_id: package.package_id,
        release_id: package.release_id,
        version: &package.version,
        name: &package.name,
        description: &package.description,
        schema_version: package.schema_version,
        adk_version: &package.adk_version,
        exports: &package.exports,
        tool_exports: &package.tool_exports,
        service_exports: &package.service_exports,
        content: &package.content,
        dependency_lock: &package.dependency_lock,
        transitive_packages: &package.transitive_packages,
        required_bindings: &package.required_bindings,
        required_capabilities: &package.required_capabilities,
        target_verification: &package.target_verification,
        provenance: &package.provenance,
        content_checksum: &package.content_checksum,
    })
}

/// Attach one exact export to a consumer project without copying its mutable
/// definition. Snapshot resolution remains the only place that materializes
/// package content.
pub fn install_component_export(
    project: &mut StudioProjectDocument,
    package: &ComponentPackage,
    export_id: Uuid,
    target: ComponentInstallTarget,
) -> Result<ComponentInstallReceipt, ComponentPackageError> {
    package.verify()?;
    let source = ComponentSourceRef::Package {
        package_id: package.package_id,
        version: package.version.clone(),
        export_id,
    };
    match &target {
        ComponentInstallTarget::Entrypoint {
            entrypoint_id,
            key,
            name,
        } => {
            let export = package.exports.get(&export_id).ok_or(
                ComponentPackageError::InstallKindMismatch {
                    export_id,
                    target: "entrypoint".into(),
                },
            )?;
            if !export
                .supported_roles
                .contains(&DependencyRole::EntrypointRoot)
            {
                return Err(ComponentPackageError::InstallKindMismatch {
                    export_id,
                    target: "entrypoint_root".into(),
                });
            }
            if project.entrypoints.contains_key(entrypoint_id) {
                return Err(ComponentPackageError::InstallConflict(format!(
                    "entrypoint `{entrypoint_id}` already exists"
                )));
            }
            let runnable = match export.runnable {
                RunnableRef::Agent(_) => RunnableRef::Agent(source),
                RunnableRef::Workflow(_) => RunnableRef::Workflow(source),
                RunnableRef::Team(_) => RunnableRef::Team(source),
            };
            let mut entrypoint = packaging_entrypoint(*entrypoint_id, key.clone(), runnable);
            entrypoint.name = name.clone();
            project.entrypoints.insert(*entrypoint_id, entrypoint);
        }
        ComponentInstallTarget::AgentTool { agent_id } => {
            let export = package.tool_exports.get(&export_id).ok_or(
                ComponentPackageError::InstallKindMismatch {
                    export_id,
                    target: "agent_tool".into(),
                },
            )?;
            let agent = project.agents.get_mut(agent_id).ok_or_else(|| {
                ComponentPackageError::InstallTargetMissing(format!("agent `{agent_id}`"))
            })?;
            let tools = match &mut agent.spec {
                AgentSpec::Llm(spec) => &mut spec.core.tools,
                AgentSpec::CodeAct(spec) => &mut spec.core.tools,
                AgentSpec::Realtime(spec) => &mut spec.tools,
                _ => {
                    return Err(ComponentPackageError::InstallKindMismatch {
                        export_id,
                        target: format!("agent kind {:?}", agent.spec.kind()),
                    });
                }
            };
            if tools
                .iter()
                .any(|reference| reference.source.as_ref() == Some(&source))
            {
                return Err(ComponentPackageError::InstallConflict(format!(
                    "export `{export_id}` is already attached to agent `{agent_id}`"
                )));
            }
            tools.push(ToolRef {
                tool_id: export.tool_id,
                source: Some(source),
            });
        }
        ComponentInstallTarget::AgentService {
            agent_id,
            service_key,
        } => {
            let export = package.service_exports.get(&export_id).ok_or(
                ComponentPackageError::InstallKindMismatch {
                    export_id,
                    target: "agent_service".into(),
                },
            )?;
            if !project.agents.contains_key(agent_id) {
                return Err(ComponentPackageError::InstallTargetMissing(format!(
                    "agent `{agent_id}`"
                )));
            }
            install_service_reference(project, package, export, service_key)?;
            let agent = project
                .agents
                .get_mut(agent_id)
                .expect("target existence checked");
            agent
                .execution_requirements
                .services
                .insert(service_key.clone());
        }
        ComponentInstallTarget::WorkflowService {
            workflow_id,
            service_key,
        } => {
            let export = package.service_exports.get(&export_id).ok_or(
                ComponentPackageError::InstallKindMismatch {
                    export_id,
                    target: "workflow_service".into(),
                },
            )?;
            if !project.workflows.contains_key(workflow_id) {
                return Err(ComponentPackageError::InstallTargetMissing(format!(
                    "workflow `{workflow_id}`"
                )));
            }
            install_service_reference(project, package, export, service_key)?;
            let workflow = project
                .workflows
                .get_mut(workflow_id)
                .expect("target existence checked");
            workflow
                .execution_requirements
                .services
                .insert(service_key.clone());
        }
    }
    Ok(ComponentInstallReceipt {
        package_id: package.package_id,
        version: package.version.clone(),
        release_id: package.release_id,
        export_id,
        target,
    })
}

fn install_service_reference(
    project: &mut StudioProjectDocument,
    package: &ComponentPackage,
    export: &ComponentServiceExport,
    service_key: &StableKey,
) -> Result<(), ComponentPackageError> {
    if project.service_requirements.contains_key(service_key) {
        return Err(ComponentPackageError::InstallConflict(format!(
            "service requirement `{service_key}` already exists"
        )));
    }
    project.service_requirements.insert(
        service_key.clone(),
        ServiceRequirement::Package {
            package_id: package.package_id,
            version: package.version.clone(),
            export_id: export.id,
        },
    );
    Ok(())
}

/// Upgrade every exact reference to one package version. Export IDs must remain
/// present in the destination release; the old revision remains immutable.
pub fn upgrade_component_package_references(
    project: &mut StudioProjectDocument,
    package_id: Uuid,
    from_version: &semver::Version,
    destination: &ComponentPackage,
) -> Result<usize, ComponentPackageError> {
    destination.verify()?;
    if destination.package_id != package_id {
        return Err(ComponentPackageError::InstallConflict(
            "upgrade destination has a different package ID".into(),
        ));
    }
    let mut value = serde_json::to_value(&*project)
        .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
    let mut exports = BTreeSet::new();
    let count = rewrite_package_versions(
        &mut value,
        package_id,
        from_version,
        &destination.version,
        &mut exports,
    );
    if count == 0 {
        return Err(ComponentPackageError::UpgradeNoReferences {
            package_id,
            version: from_version.clone(),
        });
    }
    for export_id in exports {
        if !destination.exports.contains_key(&export_id)
            && !destination.tool_exports.contains_key(&export_id)
            && !destination.service_exports.contains_key(&export_id)
        {
            return Err(ComponentPackageError::ExportMissing(export_id));
        }
    }
    *project = serde_json::from_value(value)
        .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
    Ok(count)
}

fn rewrite_package_versions(
    value: &mut JsonValue,
    package_id: Uuid,
    from_version: &semver::Version,
    to_version: &semver::Version,
    exports: &mut BTreeSet<Uuid>,
) -> usize {
    match value {
        JsonValue::Array(values) => values
            .iter_mut()
            .map(|value| {
                rewrite_package_versions(value, package_id, from_version, to_version, exports)
            })
            .sum(),
        JsonValue::Object(values) => {
            let matches = values
                .get("package_id")
                .and_then(JsonValue::as_str)
                .and_then(|value| Uuid::parse_str(value).ok())
                == Some(package_id)
                && values
                    .get("version")
                    .and_then(JsonValue::as_str)
                    .and_then(|value| semver::Version::parse(value).ok())
                    .as_ref()
                    == Some(from_version);
            let mut count = 0;
            if matches
                && let Some(export_id) = values
                    .get("export_id")
                    .and_then(JsonValue::as_str)
                    .and_then(|value| Uuid::parse_str(value).ok())
            {
                values.insert("version".into(), JsonValue::String(to_version.to_string()));
                exports.insert(export_id);
                count += 1;
            }
            count
                + values
                    .values_mut()
                    .map(|value| {
                        rewrite_package_versions(
                            value,
                            package_id,
                            from_version,
                            to_version,
                            exports,
                        )
                    })
                    .sum::<usize>()
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => 0,
    }
}

fn dependency_lock_checksum(lock: &DependencyLock) -> Result<Sha256Digest, ComponentPackageError> {
    digest(&(
        &lock.adk_version,
        &lock.components,
        &lock.edges,
        &lock.resources,
    ))
}

fn packaging_wrapper_id(
    project: &StudioProjectDocument,
    release_id: Uuid,
    export_id: Uuid,
) -> Uuid {
    let mut value = release_id.as_u128() ^ export_id.as_u128() ^ u128::MAX;
    loop {
        let id = Uuid::from_u128(value);
        if !project.agents.contains_key(&id) {
            return id;
        }
        value = value.wrapping_add(1);
    }
}

fn packaging_wrapper(
    id: Uuid,
    tool: Option<ToolRef>,
    service: Option<StableKey>,
) -> Result<AgentDefinition, ComponentPackageError> {
    let project_id = Uuid::from_u128(id.as_u128().wrapping_add(1));
    let mut bundle = CanonicalAuthoringProject::blank(project_id, "package closure resolver");
    CanonicalAuthoringProject {
        schema_version: SchemaVersion::CURRENT.to_string(),
        project_id,
        name: "package closure resolver".into(),
        description: String::new(),
        agents: vec![
            AuthoringLlmAgent {
                id,
                name: "Package closure resolver".into(),
                description: String::new(),
                provider: "package_internal".into(),
                model: "closure_resolver".into(),
                instruction: "Resolve the exported dependency closure.".into(),
                temperature: None,
                max_output_tokens: Some(1),
                x: 0.0,
                y: 0.0,
            }
            .into(),
        ],
        entrypoints: Vec::new(),
        toolsets: vec![],
        tests: None,
        workflows: Vec::new(),
        teams: Vec::new(),
    }
    .apply_to(&mut bundle)
    .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
    let mut agent = bundle
        .project
        .agents
        .remove(&id)
        .ok_or_else(|| ComponentPackageError::ExportMissing(id))?;
    let AgentSpec::Llm(spec) = &mut agent.spec else {
        return Err(ComponentPackageError::ExportMissing(id));
    };
    spec.core.model.credential = None;
    if let Some(tool) = tool {
        spec.core.tools.push(tool);
    }
    if let Some(service) = service {
        agent.execution_requirements.services.insert(service);
    }
    Ok(agent)
}

fn packaging_entrypoint(id: Uuid, key: StableKey, runnable: RunnableRef) -> EntrypointDefinition {
    let content = ContentContract {
        modalities: BTreeSet::from([ContentModality::Text]),
        mime_types: BTreeSet::from(["text/plain".into()]),
        structured_schema: None,
        stream: StreamContract {
            final_value: true,
            output_chunks: true,
            bidirectional_media: false,
        },
        max_payload_bytes: None,
    };
    EntrypointDefinition {
        id,
        key,
        name: "Package export".into(),
        description: None,
        runnable,
        interface: EntrypointInterface {
            input: content.clone(),
            output: content,
            errors: ErrorContract::default(),
            validation: InterfaceValidationPolicy {
                reject_invalid_input: true,
                output_failure: OutputValidationFailure::Fail,
                coercion_adapter: None,
            },
        },
        activations: Vec::new(),
        invocation: InvocationPolicy {
            allowed_streaming: BTreeSet::from([InvocationStreamingMode::Events]),
            default_streaming: InvocationStreamingMode::Events,
            confirmation: ConfirmationPolicy::Never,
            history_load_ceiling: None,
            max_concurrent_tools: 1,
            queue_capacity: 1,
            provider_caching: ProviderCachingPolicy::Disabled,
            max_transfer_depth: 8,
            turn_timeout: DurationSpec { millis: 60_000 },
            max_cost_micros: None,
            max_tokens: None,
            compaction: ContextCompactionPolicy::None,
        },
        session: SessionPolicy {
            lifecycle: SessionLifecycle::Stateless,
            owner: SessionOwner::PlatformUser,
            key_policy: SessionKeyPolicy::ServerGenerated,
            ttl: None,
            retain_events: false,
            concurrency: ConcurrentTurnPolicy::Reject,
            checkpoint_required: false,
            interrupt_required: false,
            resume_required: false,
            cross_turn_continuation: false,
            child_isolation: ChildIsolationPolicy {
                sessions: true,
                memory: true,
                artifacts: true,
            },
        },
        protocol_requirements: Vec::new(),
        starters: Vec::new(),
    }
}

fn runnable_parts(reference: &RunnableRef) -> (RunnableKind, &ComponentSourceRef) {
    match reference {
        RunnableRef::Agent(source) => (RunnableKind::Agent, source),
        RunnableRef::Workflow(source) => (RunnableKind::Workflow, source),
        RunnableRef::Team(source) => (RunnableKind::Team, source),
    }
}

fn component_exists(project: &StudioProjectDocument, kind: RunnableKind, id: Uuid) -> bool {
    match kind {
        RunnableKind::Agent => project.agents.contains_key(&id),
        RunnableKind::Workflow => project.workflows.contains_key(&id),
        RunnableKind::Team => project.teams.contains_key(&id),
    }
}

fn digest(value: &impl Serialize) -> Result<Sha256Digest, ComponentPackageError> {
    let bytes = normalized_json(value)
        .map_err(|error| ComponentPackageError::Serialization(error.to_string()))?;
    Sha256Digest::new(hex::encode(Sha256::digest(bytes)))
        .map_err(ComponentPackageError::Serialization)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package_fixture() -> (StudioProjectBundle, Uuid, Uuid) {
        let project_id = Uuid::from_u128(1);
        let root_id = Uuid::from_u128(2);
        let child_id = Uuid::from_u128(3);
        let unrelated_id = Uuid::from_u128(4);
        let mut bundle = CanonicalAuthoringProject::blank(project_id, "package source");
        let agent = |id, name: &str| AuthoringLlmAgent {
            id,
            name: name.into(),
            description: String::new(),
            provider: "openai".into(),
            model: "gpt-5-mini".into(),
            instruction: "Help.".into(),
            temperature: None,
            max_output_tokens: Some(128),
            x: 0.0,
            y: 0.0,
        };
        CanonicalAuthoringProject {
            schema_version: SchemaVersion::CURRENT.to_string(),
            project_id,
            name: "package source".into(),
            description: String::new(),
            agents: vec![
                agent(root_id, "Root").into(),
                agent(child_id, "Child").into(),
                agent(unrelated_id, "Unrelated").into(),
            ],
            entrypoints: Vec::new(),
            toolsets: vec![],
            tests: None,
            workflows: Vec::new(),
            teams: Vec::new(),
        }
        .apply_to(&mut bundle)
        .unwrap();
        let mut root = bundle.project.agents[&root_id].clone();
        let AgentSpec::Llm(spec) = &mut root.spec else {
            unreachable!()
        };
        spec.core
            .delegates
            .push(RunnableRef::Agent(ComponentSourceRef::Local {
                component_id: child_id,
            }));
        bundle.project.agents.insert(root_id, root);
        (bundle, root_id, unrelated_id)
    }

    #[test]
    fn publication_contains_only_reachable_closure_and_is_immutable() {
        let (mut bundle, root_id, unrelated_id) = package_fixture();
        let package = publish_component_package(
            &bundle.project,
            7,
            PublishComponentPackage {
                package_id: Uuid::from_u128(10),
                release_id: Uuid::from_u128(11),
                version: semver::Version::new(1, 2, 0),
                name: "Reusable assistant".into(),
                description: "Root plus reachable delegate".into(),
                exports: vec![ComponentExport {
                    id: Uuid::from_u128(12),
                    key: StableKey::new("assistant").unwrap(),
                    name: "Assistant".into(),
                    runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                        component_id: root_id,
                    }),
                    supported_roles: BTreeSet::from([
                        DependencyRole::EntrypointRoot,
                        DependencyRole::HandoffTarget,
                    ]),
                }],
                tool_exports: Vec::new(),
                service_exports: Vec::new(),
                publisher: "test".into(),
                created_at: "2026-08-23T00:00:00Z".into(),
                signature: None,
            },
        )
        .unwrap();
        package.verify().unwrap();
        assert_eq!(package.provenance.source_project_revision, 7);
        assert_eq!(package.content.agents.len(), 2);
        assert!(!package.content.agents.contains_key(&unrelated_id));
        assert!(package.content.entrypoints.is_empty());

        bundle.project.agents.get_mut(&root_id).unwrap().name = "Changed later".into();
        assert_eq!(package.content.agents[&root_id].name, "Root");
        package.verify().unwrap();
    }

    #[test]
    fn checksum_tampering_and_non_local_exports_fail_closed() {
        let (bundle, root_id, _) = package_fixture();
        let request = PublishComponentPackage {
            package_id: Uuid::from_u128(20),
            release_id: Uuid::from_u128(21),
            version: semver::Version::new(1, 0, 0),
            name: "Assistant".into(),
            description: String::new(),
            exports: vec![ComponentExport {
                id: Uuid::from_u128(22),
                key: StableKey::new("assistant").unwrap(),
                name: "Assistant".into(),
                runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: root_id,
                }),
                supported_roles: BTreeSet::from([DependencyRole::EntrypointRoot]),
            }],
            tool_exports: Vec::new(),
            service_exports: Vec::new(),
            publisher: "test".into(),
            created_at: "2026-08-23T00:00:00Z".into(),
            signature: None,
        };
        let mut package = publish_component_package(&bundle.project, 1, request).unwrap();
        package.content.agents.get_mut(&root_id).unwrap().name = "tampered".into();
        assert!(matches!(
            package.verify(),
            Err(ComponentPackageError::ContentChecksumMismatch { .. })
        ));
    }

    #[test]
    fn tool_and_service_exports_are_independent_reachable_roots() {
        let (mut source, _, _) = package_fixture();
        let tool_id = Uuid::from_u128(30);
        let service_key = StableKey::new("shared_memory").unwrap();
        source.project.tools.insert(
            tool_id,
            ToolDefinition {
                id: tool_id,
                key: StableKey::new("lookup").unwrap(),
                name: "Lookup".into(),
                description: "Lookup a record".into(),
                input_schema: serde_json::json!({"type": "object"}),
                output_schema: None,
                spec: ToolSpec::Builtin {
                    adapter: StableKey::new("lookup").unwrap(),
                    config: BTreeMap::new(),
                },
                credential_requirements: Vec::new(),
                annotations: BTreeMap::new(),
            },
        );
        source.project.service_requirements.insert(
            service_key.clone(),
            ServiceRequirement::Memory { durable: true },
        );
        let package_id = Uuid::from_u128(31);
        let tool_export_id = Uuid::from_u128(32);
        let service_export_id = Uuid::from_u128(33);
        let package = publish_component_package(
            &source.project,
            1,
            PublishComponentPackage {
                package_id,
                release_id: Uuid::from_u128(34),
                version: semver::Version::new(1, 0, 0),
                name: "Shared resources".into(),
                description: String::new(),
                exports: Vec::new(),
                tool_exports: vec![ComponentToolExport {
                    id: tool_export_id,
                    key: StableKey::new("lookup").unwrap(),
                    name: "Lookup".into(),
                    tool_id,
                }],
                service_exports: vec![ComponentServiceExport {
                    id: service_export_id,
                    key: service_key.clone(),
                    name: "Shared memory".into(),
                    service_key: service_key.clone(),
                }],
                publisher: "test".into(),
                created_at: "2026-08-23T00:00:00Z".into(),
                signature: None,
            },
        )
        .unwrap();
        package.verify().unwrap();
        assert!(package.content.agents.is_empty());
        assert_eq!(package.content.tools.len(), 1);
        assert_eq!(package.content.service_requirements.len(), 1);

        let (mut consumer, root_id, _) = package_fixture();
        let entrypoint_id = Uuid::from_u128(35);
        consumer.project.entrypoints.insert(
            entrypoint_id,
            packaging_entrypoint(
                entrypoint_id,
                StableKey::new("run").unwrap(),
                RunnableRef::Agent(ComponentSourceRef::Local {
                    component_id: root_id,
                }),
            ),
        );
        install_component_export(
            &mut consumer.project,
            &package,
            tool_export_id,
            ComponentInstallTarget::AgentTool { agent_id: root_id },
        )
        .unwrap();
        install_component_export(
            &mut consumer.project,
            &package,
            service_export_id,
            ComponentInstallTarget::AgentService {
                agent_id: root_id,
                service_key: service_key.clone(),
            },
        )
        .unwrap();
        let revoked = resolve_execution_snapshot_with_packages(
            &consumer.project,
            2,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([entrypoint_id]),
            },
            &[ResolvedComponentPackage {
                package: package.clone(),
                access: ComponentPackageAccess::Revoked("security issue".into()),
            }],
        );
        assert!(matches!(
            revoked,
            Err(SnapshotResolutionError::PackageRevoked { .. })
        ));
        let snapshot = resolve_execution_snapshot_with_packages(
            &consumer.project,
            2,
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
        assert!(snapshot.source.tools.contains_key(&tool_id));
        assert_eq!(
            snapshot.source.service_requirements[&service_key],
            ServiceRequirement::Memory { durable: true }
        );
        assert_eq!(snapshot.dependency_lock.resources.len(), 2);

        let parent_package_id = Uuid::from_u128(36);
        let parent_export_id = Uuid::from_u128(37);
        let parent = publish_component_package_with_packages(
            &consumer.project,
            2,
            PublishComponentPackage {
                package_id: parent_package_id,
                release_id: Uuid::from_u128(38),
                version: semver::Version::new(1, 0, 0),
                name: "Assistant with shared resources".into(),
                description: String::new(),
                exports: vec![ComponentExport {
                    id: parent_export_id,
                    key: StableKey::new("assistant").unwrap(),
                    name: "Assistant".into(),
                    runnable: RunnableRef::Agent(ComponentSourceRef::Local {
                        component_id: root_id,
                    }),
                    supported_roles: BTreeSet::from([DependencyRole::EntrypointRoot]),
                }],
                tool_exports: Vec::new(),
                service_exports: Vec::new(),
                publisher: "test".into(),
                created_at: "2026-08-23T00:00:00Z".into(),
                signature: None,
            },
            &[ResolvedComponentPackage {
                package: package.clone(),
                access: ComponentPackageAccess::Allowed,
            }],
        )
        .unwrap();
        assert_eq!(parent.transitive_packages.len(), 1);
        assert_eq!(parent.dependency_lock.resources.len(), 2);

        let downstream_id = Uuid::from_u128(39);
        let downstream_entrypoint_id = Uuid::from_u128(40);
        let mut downstream = StudioProjectDocument::new(downstream_id, "downstream");
        downstream.entrypoints.insert(
            downstream_entrypoint_id,
            packaging_entrypoint(
                downstream_entrypoint_id,
                StableKey::new("run").unwrap(),
                RunnableRef::Agent(ComponentSourceRef::Package {
                    package_id: parent_package_id,
                    version: semver::Version::new(1, 0, 0),
                    export_id: parent_export_id,
                }),
            ),
        );
        let downstream_snapshot = resolve_execution_snapshot_with_packages(
            &downstream,
            1,
            SnapshotOptions {
                target: SnapshotTarget::Native,
                entrypoint_ids: BTreeSet::from([downstream_entrypoint_id]),
            },
            &[
                ResolvedComponentPackage {
                    package: parent,
                    access: ComponentPackageAccess::Allowed,
                },
                ResolvedComponentPackage {
                    package,
                    access: ComponentPackageAccess::Allowed,
                },
            ],
        )
        .unwrap();
        assert!(downstream_snapshot.source.tools.contains_key(&tool_id));
        assert_eq!(downstream_snapshot.dependency_lock.resources.len(), 2);
    }

    #[test]
    fn package_references_reject_mutable_version_ranges() {
        let tool = serde_json::from_value::<ToolRef>(serde_json::json!({
            "tool_id": Uuid::from_u128(1),
            "source": {
                "kind": "package",
                "package_id": Uuid::from_u128(2),
                "version": "^1.0",
                "export_id": Uuid::from_u128(3)
            }
        }));
        assert!(tool.is_err());
        let service = serde_json::from_value::<ServiceRequirement>(serde_json::json!({
            "kind": "package",
            "config": {
                "package_id": Uuid::from_u128(2),
                "version": ">=1.0",
                "export_id": Uuid::from_u128(3)
            }
        }));
        assert!(service.is_err());
    }
}
