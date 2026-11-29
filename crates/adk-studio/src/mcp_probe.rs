//! Asking an MCP tool server what it offers, before an agent depends on it.
//!
//! The probe starts the server the way a run would, performs the MCP
//! handshake, lists its tools and shuts it down. It answers the two questions
//! an author has when they attach a server: does it start here, and what will
//! my agent be able to call.

use adk_tool::mcp::rmcp::{ServiceExt, transport::TokioChildProcess};
use serde::{Deserialize, Serialize};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

/// How long a server gets to start and answer. A package runner such as `npx`
/// may download the server first.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(45);
/// Most of a server's last words are enough to tell what went wrong.
const STDERR_LIMIT: usize = 600;

/// What to ask: a server to start (`command`), or a remote one (`url`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProbeRequest {
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub arguments: Vec<String>,
    /// Credential slot names. Each is read from the host environment under
    /// its upper-case spelling, or `ADK_BINDING_<NAME>`, and handed to the
    /// server under the upper-case spelling, exactly as a run does.
    #[serde(default)]
    pub credentials: Vec<String>,
    /// A remote server's streamable HTTP endpoint. When set, nothing is started.
    #[serde(default)]
    pub url: Option<String>,
    /// Headers for a remote server; each value comes from a credential slot,
    /// read the same way as `credentials`.
    #[serde(default)]
    pub headers: Vec<ProbeHeader>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ProbeHeader {
    pub name: String,
    pub credential: String,
    #[serde(default)]
    pub prefix: String,
}

impl ProbeRequest {
    /// What to probe for a saved tool server, or `None` for a kind that is
    /// not an MCP server.
    pub fn for_toolset(spec: &adk_studio_core::ToolsetSpec) -> Option<Self> {
        match spec {
            adk_studio_core::ToolsetSpec::Mcp { command, arguments, credentials } => Some(Self {
                command: command.clone(),
                arguments: arguments.clone(),
                credentials: credentials.iter().map(|credential| credential.key.to_string()).collect(),
                ..Self::default()
            }),
            adk_studio_core::ToolsetSpec::McpRemote { url, headers } => Some(Self {
                url: Some(url.clone()),
                headers: headers
                    .iter()
                    .map(|header| ProbeHeader {
                        name: header.name.clone(),
                        credential: header.credential.key.to_string(),
                        prefix: header.prefix.clone(),
                    })
                    .collect(),
                ..Self::default()
            }),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbedTool {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeReport {
    /// What the server calls itself, when it says.
    pub server: Option<String>,
    pub tools: Vec<ProbedTool>,
    /// Credential slots that had no value on this machine. The server was
    /// started without them, which is often why it lists nothing or fails.
    pub missing_credentials: Vec<String>,
    pub elapsed_ms: u64,
}

/// Why a server could not be asked. Each message is written to be shown.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProbeError {
    #[error("Enter the command that starts the server.")]
    EmptyCommand,
    #[error("`{command}` could not be started: {reason}")]
    Spawn { command: String, reason: String },
    #[error(
        "`{command}` started but did not answer as an MCP server within {seconds} seconds.{stderr}"
    )]
    Timeout {
        command: String,
        seconds: u64,
        stderr: String,
    },
    #[error("`{command}` started but the MCP handshake failed: {reason}.{stderr}")]
    Handshake {
        command: String,
        reason: String,
        stderr: String,
    },
    #[error("`{command}` connected but would not list its tools: {reason}")]
    ListTools { command: String, reason: String },
    #[error("Enter the address of the server, such as https://mcp.example.com/mcp.")]
    EmptyUrl,
    #[error("{url} could not be reached as an MCP server: {reason}")]
    Unreachable { url: String, reason: String },
}

impl ProbeError {
    /// Stable code for scripts and agents.
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptyCommand => "tool_server_command_empty",
            Self::Spawn { .. } => "tool_server_not_started",
            Self::Timeout { .. } => "tool_server_timeout",
            Self::Handshake { .. } => "tool_server_handshake_failed",
            Self::ListTools { .. } => "tool_server_list_failed",
            Self::EmptyUrl => "tool_server_url_empty",
            Self::Unreachable { .. } => "tool_server_unreachable",
        }
    }
}

/// The environment variable a server reads a credential slot from.
pub fn credential_variable(slot: &str) -> String {
    slot.to_ascii_uppercase().replace('-', "_")
}

fn said(stderr: &str) -> String {
    let text = stderr.trim();
    if text.is_empty() {
        return String::new();
    }
    let tail: String = text
        .chars()
        .rev()
        .take(STDERR_LIMIT)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!(" It said: {tail}")
}

/// A credential slot's value on this machine, read the way a run reads it.
fn credential_value(slot: &str) -> Option<String> {
    let variable = credential_variable(slot);
    std::env::var(format!("ADK_BINDING_{variable}"))
        .or_else(|_| std::env::var(&variable))
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// The part of a transport error a person can act on. The HTTP client wraps
/// the server's own answer ("HTTP 401 Unauthorized: ...") in the names of
/// its internal types.
pub fn plain_transport_error(error: &str) -> String {
    let error = error.trim();
    if let Some((_, answer)) = error.split_once("unexpected server response: ") {
        return answer
            .trim_end_matches(", when send initialize request")
            .trim()
            .to_owned();
    }
    for marker in ["Connection refused", "dns error", "certificate", "error sending request"] {
        if error.contains(marker) {
            return match marker {
                "Connection refused" => "nothing is listening at that address".into(),
                "dns error" => "the host name could not be resolved".into(),
                "certificate" => "its TLS certificate was not accepted".into(),
                _ => "the request could not be sent; check the address and that the server is running".into(),
            };
        }
    }
    error
        .trim_start_matches("tool.internal: ")
        .trim_start_matches("failed to connect to MCP server: ")
        .to_owned()
}

/// Connect to a remote server, list its tools, disconnect.
async fn probe_remote(request: &ProbeRequest, url: &str, timeout: Duration) -> Result<ProbeReport, ProbeError> {
    use adk_core::Toolset;
    let started = Instant::now();
    let mut builder = adk_tool::mcp::McpHttpClientBuilder::new(url).timeout(timeout);
    let mut missing_credentials = Vec::new();
    for header in &request.headers {
        match credential_value(&header.credential) {
            Some(value) => builder = builder.header(header.name.trim(), format!("{}{value}", header.prefix)),
            None => missing_credentials.push(header.credential.clone()),
        }
    }
    let unreachable = |reason: String| {
        let mut reason = reason;
        if !missing_credentials.is_empty() {
            reason.push_str(&format!(
                ". The credential {} has no value on this machine, so its header was not sent",
                missing_credentials
                    .iter()
                    .map(|slot| format!("`{slot}` ({})", credential_variable(slot)))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        ProbeError::Unreachable { url: url.into(), reason }
    };
    let toolset = tokio::time::timeout(timeout, builder.connect())
        .await
        .map_err(|_| unreachable(format!("no answer within {} seconds", timeout.as_secs())))?
        .map_err(|error| unreachable(plain_transport_error(&error.to_string())))?;
    let ctx: std::sync::Arc<dyn adk_core::ReadonlyContext> =
        std::sync::Arc::new(adk_tool::SimpleToolContext::new("studio-probe"));
    let listed = tokio::time::timeout(timeout, toolset.tools(ctx)).await;
    toolset.close().await;
    let tools = listed
        .map_err(|_| ProbeError::ListTools {
            command: url.into(),
            reason: format!("no answer within {} seconds", timeout.as_secs()),
        })?
        .map_err(|error| ProbeError::ListTools { command: url.into(), reason: error.to_string() })?;
    Ok(ProbeReport {
        server: None,
        tools: tools
            .iter()
            .map(|tool| ProbedTool {
                name: tool.name().to_string(),
                description: tool.description().to_string(),
            })
            .collect(),
        missing_credentials,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

/// Start the server, list its tools, stop it. A remote server is connected to instead.
pub async fn probe(request: &ProbeRequest, timeout: Duration) -> Result<ProbeReport, ProbeError> {
    if let Some(url) = request.url.as_deref() {
        let url = url.trim();
        if url.is_empty() {
            return Err(ProbeError::EmptyUrl);
        }
        return probe_remote(request, url, timeout).await;
    }
    let program = request.command.trim();
    if program.is_empty() {
        return Err(ProbeError::EmptyCommand);
    }
    let started = Instant::now();
    let mut command = tokio::process::Command::new(program);
    command.args(&request.arguments).kill_on_drop(true);
    let mut missing_credentials = Vec::new();
    for slot in &request.credentials {
        let variable = credential_variable(slot);
        match std::env::var(format!("ADK_BINDING_{variable}")).or_else(|_| std::env::var(&variable))
        {
            Ok(value) if !value.trim().is_empty() => {
                command.env(&variable, value);
            }
            _ => missing_credentials.push(slot.clone()),
        }
    }
    let (transport, stderr) = TokioChildProcess::builder(command)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| ProbeError::Spawn {
            command: program.into(),
            reason: if error.kind() == std::io::ErrorKind::NotFound {
                "no such program was found. Check the spelling, or give its full path".into()
            } else {
                error.to_string()
            },
        })?;
    // Keep what the server writes to stderr; it is the only explanation there
    // is when the handshake does not happen.
    let captured = std::sync::Arc::new(tokio::sync::Mutex::new(String::new()));
    if let Some(mut stderr) = stderr {
        let captured = captured.clone();
        tokio::spawn(async move {
            let mut buffer = [0_u8; 1024];
            while let Ok(read) = stderr.read(&mut buffer).await {
                if read == 0 {
                    break;
                }
                let mut text = captured.lock().await;
                text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                if text.len() > 16 * 1024 {
                    let cut = text.len() - 8 * 1024;
                    let cut = (cut..text.len())
                        .find(|index| text.is_char_boundary(*index))
                        .unwrap_or(0);
                    text.drain(..cut);
                }
            }
        });
    }
    let stderr_text = || async {
        // Give the reader a moment to drain what the dying process wrote.
        tokio::time::sleep(Duration::from_millis(50)).await;
        said(&captured.lock().await)
    };
    let client = match tokio::time::timeout(timeout, ().serve(transport)).await {
        Err(_) => {
            return Err(ProbeError::Timeout {
                command: program.into(),
                seconds: timeout.as_secs(),
                stderr: stderr_text().await,
            });
        }
        Ok(Err(error)) => {
            return Err(ProbeError::Handshake {
                command: program.into(),
                reason: error.to_string(),
                stderr: stderr_text().await,
            });
        }
        Ok(Ok(client)) => client,
    };
    let server = client
        .peer_info()
        .and_then(|info| info.server_info.clone())
        .map(|server| {
            let name = server.name.to_string();
            let version = server.version.to_string();
            if version.is_empty() {
                name
            } else {
                format!("{name} {version}")
            }
        });
    let listed = tokio::time::timeout(timeout, client.list_all_tools()).await;
    let _ = client.cancel().await;
    let tools = match listed {
        Err(_) => {
            return Err(ProbeError::ListTools {
                command: program.into(),
                reason: format!("no answer within {} seconds", timeout.as_secs()),
            });
        }
        Ok(Err(error)) => {
            return Err(ProbeError::ListTools {
                command: program.into(),
                reason: error.to_string(),
            });
        }
        Ok(Ok(tools)) => tools,
    };
    Ok(ProbeReport {
        server,
        tools: tools
            .into_iter()
            .map(|tool| ProbedTool {
                name: tool.name.to_string(),
                description: tool
                    .description
                    .map(|description| description.to_string())
                    .unwrap_or_default(),
            })
            .collect(),
        missing_credentials,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_error_reads_as_what_the_server_said() {
        assert_eq!(
            plain_transport_error(
                "tool.internal: failed to connect to MCP server: Send message error Transport [rmcp::transport::worker::WorkerTransport<x>] error: unexpected server response: HTTP 401 Unauthorized: a bearer token is required, when send initialize request"
            ),
            "HTTP 401 Unauthorized: a bearer token is required"
        );
        assert_eq!(
            plain_transport_error("tool.internal: failed to connect to MCP server: Client error: error sending request for url (http://127.0.0.1:1/mcp): Connection refused"),
            "nothing is listening at that address"
        );
        assert_eq!(plain_transport_error("tool.internal: something else"), "something else");
    }

    #[tokio::test]
    async fn an_empty_address_is_refused_before_anything_connects() {
        let request = ProbeRequest { url: Some("  ".into()), ..ProbeRequest::default() };
        assert_eq!(probe(&request, DEFAULT_TIMEOUT).await.unwrap_err(), ProbeError::EmptyUrl);
    }

    #[tokio::test]
    async fn a_closed_port_is_unreachable_and_names_the_missing_credential() {
        let request = ProbeRequest {
            url: Some("http://127.0.0.1:9/mcp".into()),
            headers: vec![ProbeHeader {
                name: "Authorization".into(),
                credential: "studio_probe_never_set".into(),
                prefix: "Bearer ".into(),
            }],
            ..ProbeRequest::default()
        };
        let error = probe(&request, Duration::from_secs(5)).await.unwrap_err();
        assert_eq!(error.code(), "tool_server_unreachable");
        let message = error.to_string();
        assert!(message.contains("could not be sent; check the address"), "{message}");
        assert!(message.contains("`studio_probe_never_set` (STUDIO_PROBE_NEVER_SET)"), "{message}");
    }

    #[tokio::test]
    async fn an_empty_command_is_refused_before_anything_starts() {
        let error = probe(&ProbeRequest::default(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert_eq!(error, ProbeError::EmptyCommand);
        assert_eq!(error.code(), "tool_server_command_empty");
    }

    #[tokio::test]
    async fn a_program_that_does_not_exist_says_so() {
        let error = probe(
            &ProbeRequest {
                command: "adk-studio-no-such-tool-server".into(),
                ..Default::default()
            },
            DEFAULT_TIMEOUT,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "tool_server_not_started");
        assert!(error.to_string().contains("no such program"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_that_is_not_an_mcp_server_reports_what_it_said() {
        let error = probe(
            &ProbeRequest {
                command: "sh".into(),
                arguments: vec!["-c".into(), "echo 'missing API key' >&2; exit 3".into()],
                ..Default::default()
            },
            Duration::from_secs(10),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "tool_server_handshake_failed");
        assert!(error.to_string().contains("missing API key"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_silent_program_times_out() {
        let error = probe(
            &ProbeRequest {
                command: "sleep".into(),
                arguments: vec!["30".into()],
                ..Default::default()
            },
            Duration::from_millis(400),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), "tool_server_timeout");
    }

    #[test]
    fn a_slot_is_read_under_its_upper_case_name() {
        assert_eq!(credential_variable("github-token"), "GITHUB_TOKEN");
        assert_eq!(credential_variable("orders_key"), "ORDERS_KEY");
    }
}
