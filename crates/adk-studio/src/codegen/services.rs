//! Project services → runner builder calls.
//!
//! This module exists because v2 does not have it. Its
//! `generate_runner_builder` carries a doc comment listing
//! "Requirement 1.2: Conditionally include `.artifact_service()`", and the
//! string `artifact_service` appears nowhere else in the whole crate. So a
//! project with `LoadArtifactsTool` compiles, and then
//! `adk_tool::builtin::load_artifacts` returns
//! `AdkError::tool("ArtifactService not available")` on the first call.
//!
//! Requirement 5.2, design §5.

use crate::schema::{ArtifactBackend, Embedder, MemoryBackend, ProjectServices, RagStore};

/// `use` lines the configured services require.
pub fn imports(s: &ProjectServices) -> Vec<&'static str> {
    let mut out = Vec::new();
    match s.artifact {
        ArtifactBackend::None => {}
        ArtifactBackend::InMemory => {
            out.push("use adk_artifact::{ArtifactService, InMemoryArtifactService};")
        }
        ArtifactBackend::File => {
            out.push("use adk_artifact::{ArtifactService, FileArtifactService};")
        }
        ArtifactBackend::Platform => out.push("use adk_artifact::ArtifactService;"),
    }
    match s.memory {
        MemoryBackend::None => {}
        MemoryBackend::InMemory | MemoryBackend::Postgres => {
            out.push("use adk_memory::{InMemoryMemoryService, MemoryServiceAdapter};")
        }
    }
    if s.rag.is_some() {
        out.push("use adk_rag::{RagConfig, RagPipeline, RagTool};");
    }
    if s.telemetry.is_some() {
        out.push("use adk_telemetry::init_tracing;");
    }
    out
}

/// Statements that construct the services, before the runner is built.
pub fn construct(s: &ProjectServices) -> String {
    let mut code = String::new();

    match s.artifact {
        ArtifactBackend::None => {}
        ArtifactBackend::InMemory => code.push_str(
            "    let artifacts: Arc<dyn ArtifactService> = \
             Arc::new(InMemoryArtifactService::new());\n",
        ),
        ArtifactBackend::File => code.push_str(
            "    let artifacts: Arc<dyn ArtifactService> = \
             Arc::new(FileArtifactService::new(\"./artifacts\")?);\n",
        ),
        ArtifactBackend::Platform => {
            // Deliberately not fabricated: adk-artifact ships only file and
            // in-memory implementations, so this needs one written against the
            // platform API. Emitting a stub that compiles and fails at run time
            // is the defect this module exists to remove.
            code.push_str(
                "    // The platform artifact store needs an ArtifactService \
                 implementation that\n    // adk-artifact does not ship. Configure a different \
                 backend, or supply one.\n    compile_error!(\"platform artifact store not yet \
                 implemented\");\n",
            );
        }
    }

    if s.memory != MemoryBackend::None {
        code.push_str(
            "    let memory_service = Arc::new(InMemoryMemoryService::new());\n\
             \x20   let memory: Arc<dyn adk_core::Memory> = \
             Arc::new(MemoryServiceAdapter::new(memory_service, \"studio\", \"studio_user\"));\n",
        );
        if s.memory == MemoryBackend::Postgres {
            code.push_str(
                "    // NOTE: Postgres-backed memory needs a durable MemoryService; the \
                 in-memory\n    // one above is per-process and non-durable.\n",
            );
        }
    }

    if let Some(rag) = &s.rag {
        let store = match rag.store {
            RagStore::InMemory => "Arc::new(adk_rag::InMemoryVectorStore::new())",
            RagStore::PgVector => "Arc::new(adk_rag::PgVectorStore::new(&database_url).await?)",
        };
        let embedder = match rag.embedder {
            Embedder::Gemini => "adk_rag::GeminiEmbeddingProvider::from_env()?",
            Embedder::OpenAi => "adk_rag::OpenAIEmbeddingProvider::from_env()?",
        };
        code.push_str(&format!(
            "    let rag_config = RagConfig {{\n\
             \x20       chunk_size: {},\n\
             \x20       chunk_overlap: {},\n\
             \x20       top_k: {},\n\
             \x20       similarity_threshold: {:?},\n\
             \x20   }};\n\
             \x20   let rag = Arc::new(\n\
             \x20       RagPipeline::builder()\n\
             \x20           .config(rag_config)\n\
             \x20           .embedding_provider(Arc::new({embedder}))\n\
             \x20           .vector_store({store})\n\
             \x20           .build()?,\n\
             \x20   );\n",
            rag.config.chunk_size,
            rag.config.chunk_overlap,
            rag.config.top_k,
            rag.config.similarity_threshold,
        ));
    }

    if let Some(t) = &s.telemetry {
        code.push_str(&format!(
            "    init_tracing(\"{}\")?;\n",
            crate::codegen::escape::escape_rust_string(&t.otlp_endpoint)
        ));
    }

    code
}

/// Builder calls to chain onto `Runner::builder()`.
///
/// The whole point of this module: these lines were documented and never
/// emitted.
pub fn builder_calls(s: &ProjectServices) -> String {
    let mut code = String::new();
    if s.artifact != ArtifactBackend::None {
        code.push_str("        .artifact_service(artifacts.clone())\n");
    }
    if s.memory != MemoryBackend::None {
        code.push_str("        .memory(memory.clone())\n");
    }
    code
}

/// Cargo dependencies the configured services add.
pub fn dependencies(s: &ProjectServices) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if s.artifact != ArtifactBackend::None {
        out.push(("adk-artifact", "3.0.0"));
    }
    if s.memory != MemoryBackend::None {
        out.push(("adk-memory", "3.0.0"));
    }
    if let Some(rag) = &s.rag {
        out.push(("adk-rag", "3.0.0"));
        if rag.store == RagStore::PgVector {
            out.push(("sqlx", "0.8"));
        }
    }
    if s.telemetry.is_some() {
        out.push(("adk-telemetry", "3.0.0"));
    }
    out
}
