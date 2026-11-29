//! Studio: teams of workflows, verified before they run.
//!
//! Ships beside `adk-studio` rather than replacing it, so neither blocks the
//! other. See `docs/specs/studio-next/` for requirements, design and tasks.

pub mod aml;
pub mod builder;
pub mod canonical_templates;
pub mod chat;
pub mod check;
pub mod cli;
pub mod codegen;
pub mod compare;
pub mod cutover;
pub mod describe;
pub mod drawn;
pub mod endpoints;
pub mod eval;
pub mod evaluation_evidence;
pub mod external_deploy;
pub mod findings;
pub mod housekeeping;
pub mod library;
pub mod local_host;
pub mod local_run;
pub mod mcp;
pub mod mcp_probe;
pub mod metering;
pub mod migrate;
pub mod native_target;
pub mod patch;
pub mod pipeline;
pub mod preview;
pub mod publish;
pub mod release;
pub mod replay;
pub mod run_history;
pub mod schedules;
pub mod runtime;
pub mod schema;
pub mod server;
pub mod start;
pub mod store;
pub mod target_capabilities;
pub mod target_worker;
pub mod template;
pub mod test_history;
pub mod test_run;
pub mod workspace_store;

pub use schema::{ProjectSchema, RuntimeTarget, SCHEMA_VERSION};
