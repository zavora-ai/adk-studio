//! Infrastructure-free canonical document contract for ADK Studio.
//!
//! This crate owns authored project semantics, presentation layout, stable
//! references, validation, and normalized checksums. It intentionally has no
//! database, HTTP, cloud, UI, or Enterprise dependency.

mod agent;
mod authoring;
mod checksum;
mod component_package;
mod document;
mod entrypoint;
mod evaluation;
mod identity;
mod layout;
mod migration;
mod refs;
mod requirements;
mod runtime_protocol;
mod snapshot;
mod team;
mod template;
mod validation;
mod workflow;

pub use agent::*;
pub use authoring::*;
pub use checksum::*;
pub use component_package::*;
pub use document::*;
pub use entrypoint::*;
pub use evaluation::*;
pub use identity::*;
pub use layout::*;
pub use migration::*;
pub use refs::*;
pub use requirements::*;
pub use runtime_protocol::*;
pub use snapshot::*;
pub use team::*;
pub use template::*;
pub use validation::*;
pub use workflow::*;

/// JSON value used for JSON Schema documents and namespaced provider data.
pub type JsonValue = serde_json::Value;

/// A JSON Schema value retained without converting it into runtime objects.
pub type JsonSchema = serde_json::Value;

// Compiles and runs the README's samples as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
