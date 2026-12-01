//! Where Studio reaches each model provider, and which models it offers there.
//!
//! A provider can be pointed at any endpoint that speaks its API: a server on
//! this machine, a company or regional gateway, a router. The variable is the
//! one the provider's own SDKs read, so a machine set up for them works as it
//! is:
//!
//! - `OPENAI_BASE_URL` for anything that speaks OpenAI's Chat Completions
//!   (vLLM, Ollama, LM Studio, LiteLLM and most gateways), with the `/v1`
//!   included, as in `http://localhost:8000/v1`.
//! - `ANTHROPIC_BASE_URL` for anything that speaks Anthropic's Messages API,
//!   without the `/v1`, as in `https://gateway.example.com/anthropic`.
//!
//! The builder, every agent Studio runs, the preview worker and an exported
//! project all read the same variable, and the model list asks the same
//! endpoint, so what the list offers is what an agent can use.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The providers Studio builds models for, in the order it offers them.
pub const PROVIDERS: &[&str] = &["anthropic", "gemini", "openai"];

/// Every variable that names a provider's endpoint.
pub const BASE_URL_VARIABLES: &[&str] = &["OPENAI_BASE_URL", "ANTHROPIC_BASE_URL"];

/// The variable naming `provider`'s endpoint, for a provider that can have one.
pub fn base_url_variable(provider: &str) -> Option<&'static str> {
    match provider {
        "openai" => Some("OPENAI_BASE_URL"),
        "anthropic" => Some("ANTHROPIC_BASE_URL"),
        _ => None,
    }
}

/// The variables a provider's key is read from, the usual one first.
pub fn key_variables(provider: &str) -> &'static [&'static str] {
    match provider {
        "openai" => &["OPENAI_API_KEY"],
        "anthropic" => &["ANTHROPIC_API_KEY"],
        "gemini" => &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        _ => &[],
    }
}

/// The provider's own endpoint, used when no base URL is set.
pub fn default_endpoint(provider: &str) -> Option<&'static str> {
    match provider {
        "openai" => Some("https://api.openai.com/v1"),
        "anthropic" => Some("https://api.anthropic.com"),
        "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
        _ => None,
    }
}

/// Check a base URL and put it in the form clients expect: absolute, `https`
/// (or `http`), with a host, no trailing slash.
///
/// Anthropic's client sends its key only over `https`, or `http` to this
/// machine, so a plain `http` address elsewhere is refused here with the
/// reason rather than when the first agent runs. An OpenAI-compatible server
/// on the local network commonly has no TLS and a placeholder key, so `http`
/// is allowed for it.
pub fn check_base_url(provider: &str, value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let parsed = url::Url::parse(trimmed)
        .map_err(|error| format!("`{trimmed}` is not a full URL ({error}); write it as https://host/path"))?;
    // `localhost:8000` parses as the scheme `localhost`: an address without
    // `http://` in front, which is what the person meant.
    if parsed.cannot_be_a_base() {
        return Err(format!("`{trimmed}` is not a full URL; write it with http:// or https:// in front"));
    }
    let host = parsed.host_str().unwrap_or_default();
    match parsed.scheme() {
        "https" => {}
        "http" if provider != "anthropic" || is_loopback(host) => {}
        "http" => {
            return Err(format!(
                "`{trimmed}` would send the Anthropic key unencrypted; use https://, or http:// only for a server on this machine"
            ));
        }
        other => return Err(format!("`{trimmed}` uses `{other}:`; use https:// or http://")),
    }
    if host.is_empty() {
        return Err(format!("`{trimmed}` has no host"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("a base URL must not carry a user name or password; put the key in the API key variable".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(format!("`{trimmed}` has a query or fragment; give only the address the API paths follow"));
    }
    Ok(trimmed.trim_end_matches('/').to_string())
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// The endpoint set for `provider` with its base-URL variable, checked; `None`
/// when none is set (or the provider cannot have one).
pub fn base_url(provider: &str) -> Result<Option<String>, String> {
    base_url_from(provider, |variable| std::env::var(variable).ok())
}

/// [`base_url`], with the variables read by `read`.
pub fn base_url_from(
    provider: &str,
    read: impl Fn(&str) -> Option<String>,
) -> Result<Option<String>, String> {
    let Some(variable) = base_url_variable(provider) else {
        return Ok(None);
    };
    match read(variable) {
        Some(value) if !value.trim().is_empty() => check_base_url(provider, &value)
            .map(Some)
            .map_err(|problem| format!("{variable}: {problem}")),
        _ => Ok(None),
    }
}

/// The provider's key from the environment, if one is set.
pub fn key(provider: &str) -> Option<String> {
    key_variables(provider).iter().find_map(|variable| {
        std::env::var(variable)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })
}

/// Where a provider is reached, in words for a person: its endpoint, and
/// whether that is the provider's own or one set with a variable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub provider: String,
    pub url: String,
    /// Set with the provider's base-URL variable rather than the provider's own.
    pub custom: bool,
    /// The variable that set it, when `custom`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable: Option<String>,
}

/// The endpoint `provider` is reached at now.
pub fn endpoint(provider: &str) -> Result<Endpoint, ModelsError> {
    let own = default_endpoint(provider).ok_or_else(|| ModelsError::UnknownProvider(provider.into()))?;
    Ok(match base_url(provider).map_err(ModelsError::BadEndpoint)? {
        Some(url) => Endpoint {
            provider: provider.into(),
            url,
            custom: true,
            variable: base_url_variable(provider).map(String::from),
        },
        None => Endpoint {
            provider: provider.into(),
            url: own.into(),
            custom: false,
            variable: None,
        },
    })
}

/// The models one endpoint offers for conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelList {
    pub endpoint: Endpoint,
    pub models: Vec<ListedModel>,
    /// Models the endpoint listed that cannot hold a conversation (embeddings,
    /// speech, images), left out of `models`.
    pub hidden: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedModel {
    /// The exact id an agent's model is set to.
    pub id: String,
    /// The endpoint's own name for it, when it gives one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModelsError {
    #[error("`{0}` is not a provider Studio builds models for (anthropic, gemini or openai)")]
    UnknownProvider(String),
    #[error("no {provider} key is set: set {variables} in the environment Studio is started from")]
    NoKey { provider: String, variables: String },
    #[error("{0}")]
    BadEndpoint(String),
    #[error("{endpoint} could not be reached: {detail}")]
    Unreachable { endpoint: String, detail: String },
    #[error("{endpoint} refused the key ({status}): {detail}")]
    KeyRefused { endpoint: String, status: u16, detail: String },
    #[error("{endpoint} answered {status}: {detail}")]
    Failed { endpoint: String, status: u16, detail: String },
    #[error("{endpoint} did not answer with a model list: {detail}")]
    Unreadable { endpoint: String, detail: String },
}

impl ModelsError {
    /// Whether the person asking can fix it (a 4xx) or the endpoint failed.
    pub fn is_callers(&self) -> bool {
        matches!(
            self,
            Self::UnknownProvider(_) | Self::NoKey { .. } | Self::BadEndpoint(_)
        )
    }
}

/// How long a model list is kept before the endpoint is asked again.
const KEEP_FOR: Duration = Duration::from_secs(10 * 60);
const ASK_TIMEOUT: Duration = Duration::from_secs(20);

type Kept = HashMap<(String, String), (Instant, ModelList)>;

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

/// The models `provider` offers at its endpoint now, with the provider's key
/// from the environment. A list is kept for ten minutes unless `refresh`.
pub async fn list_models(provider: &str, refresh: bool) -> Result<ModelList, ModelsError> {
    let endpoint = endpoint(provider)?;
    let key = key(provider).ok_or_else(|| ModelsError::NoKey {
        provider: provider.into(),
        variables: key_variables(provider).join(" or "),
    })?;
    let slot = (provider.to_string(), endpoint.url.clone());
    if !refresh
        && let Some((at, list)) = kept().lock().expect("model list cache").get(&slot)
        && at.elapsed() < KEEP_FOR
    {
        return Ok(list.clone());
    }
    let list = list_models_at(endpoint, &key).await?;
    kept()
        .lock()
        .expect("model list cache")
        .insert(slot, (Instant::now(), list.clone()));
    Ok(list)
}

/// Ask one endpoint for its models with `key`.
pub async fn list_models_at(endpoint: Endpoint, key: &str) -> Result<ModelList, ModelsError> {
    let client = reqwest::Client::builder()
        .timeout(ASK_TIMEOUT)
        .build()
        .map_err(|error| ModelsError::Unreachable {
            endpoint: endpoint.url.clone(),
            detail: error.to_string(),
        })?;
    let base = endpoint.url.trim_end_matches('/');
    let request = match endpoint.provider.as_str() {
        "openai" => client.get(format!("{base}/models")).bearer_auth(key),
        "anthropic" => client
            .get(format!("{base}/v1/models"))
            .query(&[("limit", "1000")])
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01"),
        "gemini" => client
            .get(format!("{base}/models"))
            .query(&[("pageSize", "1000")])
            .header("x-goog-api-key", key),
        other => return Err(ModelsError::UnknownProvider(other.into())),
    };
    let response = request.send().await.map_err(|error| ModelsError::Unreachable {
        endpoint: endpoint.url.clone(),
        detail: without_key(&plain_error(&error), key),
    })?;
    let status = response.status();
    let body = response.text().await.map_err(|error| ModelsError::Unreachable {
        endpoint: endpoint.url.clone(),
        detail: without_key(&plain_error(&error), key),
    })?;
    if !status.is_success() {
        let detail = without_key(&error_message(&body), key);
        return Err(match status.as_u16() {
            401 | 403 => ModelsError::KeyRefused {
                endpoint: endpoint.url.clone(),
                status: status.as_u16(),
                detail,
            },
            code => ModelsError::Failed {
                endpoint: endpoint.url.clone(),
                status: code,
                detail,
            },
        });
    }
    let unreadable = |detail: String| ModelsError::Unreadable {
        endpoint: endpoint.url.clone(),
        detail,
    };
    let value: serde_json::Value =
        serde_json::from_str(&body).map_err(|error| unreadable(error.to_string()))?;
    let (models, hidden) = match endpoint.provider.as_str() {
        "gemini" => read_gemini(&value),
        _ => read_listing(&value),
    }
    .map_err(unreadable)?;
    Ok(ModelList {
        endpoint,
        models,
        hidden,
    })
}

/// OpenAI's and Anthropic's shape: `{"data": [{"id": …, "display_name"?: …}]}`.
/// Anthropic lists newest first, and so does this; an OpenAI-compatible
/// endpoint lists in no useful order, so those are sorted by id.
fn read_listing(value: &serde_json::Value) -> Result<(Vec<ListedModel>, usize), String> {
    let entries = value["data"]
        .as_array()
        .ok_or_else(|| "it has no `data` list".to_string())?;
    let mut models = Vec::new();
    let mut hidden = 0;
    for entry in entries {
        let Some(id) = entry["id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if !holds_a_conversation(id) {
            hidden += 1;
            continue;
        }
        let name = entry["display_name"].as_str().map(String::from);
        models.push(ListedModel { id: id.into(), name });
    }
    if models.iter().all(|model| model.name.is_none()) {
        models.sort_by(|a, b| a.id.cmp(&b.id));
    }
    models.dedup_by(|a, b| a.id == b.id);
    Ok((models, hidden))
}

/// Gemini's shape: `{"models": [{"name": "models/…", "displayName": …,
/// "supportedGenerationMethods": [...]}]}`; only models that generate content.
fn read_gemini(value: &serde_json::Value) -> Result<(Vec<ListedModel>, usize), String> {
    let entries = value["models"]
        .as_array()
        .ok_or_else(|| "it has no `models` list".to_string())?;
    let mut models = Vec::new();
    let mut hidden = 0;
    for entry in entries {
        let Some(id) = entry["name"].as_str().map(|name| name.trim_start_matches("models/")) else {
            continue;
        };
        let generates = entry["supportedGenerationMethods"]
            .as_array()
            .is_some_and(|methods| methods.iter().any(|method| method == "generateContent"));
        if !generates || !holds_a_conversation(id) {
            hidden += 1;
            continue;
        }
        models.push(ListedModel {
            id: id.into(),
            name: entry["displayName"].as_str().map(String::from),
        });
    }
    Ok((models, hidden))
}

/// Whether a model id names one that can hold a conversation. Endpoints list
/// embedding, speech, transcription, image and moderation models beside chat
/// models; an agent can use none of them.
fn holds_a_conversation(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    const NOT_CONVERSATION: &[&str] = &[
        "embed", "tts", "whisper", "transcribe", "dall-e", "gpt-image", "imagen", "sora", "veo",
        "moderation", "realtime", "-audio", "babbage-002", "davinci-002", "aqa",
    ];
    !NOT_CONVERSATION.iter().any(|word| id.contains(word))
}

/// The message in an error body (`{"error": {"message": …}}` or
/// `{"error": "…"}`), else the start of the body.
fn error_message(body: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = parsed.as_ref().and_then(|value| {
        value["error"]["message"]
            .as_str()
            .or_else(|| value["error"].as_str())
            .or_else(|| value["message"].as_str())
            .map(String::from)
    });
    let text = message.unwrap_or_else(|| body.trim().to_string());
    let text = if text.is_empty() { "no detail given".to_string() } else { text };
    text.chars().take(300).collect()
}

/// A transport error in words; the endpoint is already named beside it.
fn plain_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("no answer in {} seconds", ASK_TIMEOUT.as_secs());
    }
    if error.is_connect() {
        return "nothing answered at that address".into();
    }
    error.to_string()
}

fn without_key(text: &str, key: &str) -> String {
    if key.len() < 8 {
        return text.to_string();
    }
    text.replace(key, "[key]")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderMap;
    use axum::{Json, Router, routing::get};
    use std::sync::Arc;

    #[test]
    fn base_urls_are_checked_and_tidied() {
        assert_eq!(
            check_base_url("openai", " https://api.openai.com/v1/ ").unwrap(),
            "https://api.openai.com/v1"
        );
        assert_eq!(
            check_base_url("openai", "http://10.0.0.5:8000/v1").unwrap(),
            "http://10.0.0.5:8000/v1"
        );
        assert_eq!(
            check_base_url("anthropic", "http://127.0.0.1:4000").unwrap(),
            "http://127.0.0.1:4000"
        );
        assert_eq!(
            check_base_url("anthropic", "http://localhost:4000/").unwrap(),
            "http://localhost:4000"
        );
        assert!(check_base_url("anthropic", "http://gateway.internal").unwrap_err().contains("unencrypted"));
        assert!(check_base_url("openai", "api.openai.com/v1").is_err());
        assert!(check_base_url("openai", "localhost:8000/v1").unwrap_err().contains("http:// or https:// in front"));
        assert!(check_base_url("openai", "ftp://example.com").unwrap_err().contains("ftp"));
        assert!(check_base_url("openai", "https://user:pw@example.com/v1").unwrap_err().contains("password"));
        assert!(check_base_url("openai", "https://example.com/v1?key=1").unwrap_err().contains("query"));
    }

    #[test]
    fn only_conversation_models_are_offered() {
        let (models, hidden) = read_listing(&serde_json::json!({ "data": [
            { "id": "gpt-5-mini" }, { "id": "text-embedding-3-large" }, { "id": "whisper-1" },
            { "id": "gpt-4o-mini-tts" }, { "id": "dall-e-3" }, { "id": "gpt-5" }, { "id": "gpt-5" },
            { "id": "omni-moderation-latest" }, { "id": "" }, { "object": "model" }
        ]}))
        .unwrap();
        let ids: Vec<_> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(ids, ["gpt-5", "gpt-5-mini"]);
        assert_eq!(hidden, 5);
    }

    #[test]
    fn anthropic_order_and_names_are_kept() {
        let (models, _) = read_listing(&serde_json::json!({ "data": [
            { "id": "claude-opus-5-5", "display_name": "Claude Opus 5.5" },
            { "id": "claude-haiku-5-5", "display_name": "Claude Haiku 5.5" }
        ]}))
        .unwrap();
        assert_eq!(models[0].id, "claude-opus-5-5");
        assert_eq!(models[0].name.as_deref(), Some("Claude Opus 5.5"));
    }

    #[test]
    fn gemini_lists_only_models_that_generate() {
        let (models, hidden) = read_gemini(&serde_json::json!({ "models": [
            { "name": "models/gemini-3.8-flash", "displayName": "Gemini 3.8 Flash",
              "supportedGenerationMethods": ["generateContent", "countTokens"] },
            { "name": "models/gemini-embedding-001", "supportedGenerationMethods": ["embedContent"] }
        ]}))
        .unwrap();
        assert_eq!(models, vec![ListedModel { id: "gemini-3.8-flash".into(), name: Some("Gemini 3.8 Flash".into()) }]);
        assert_eq!(hidden, 1);
    }

    #[test]
    fn error_bodies_become_a_sentence() {
        assert_eq!(error_message(r#"{"error":{"message":"Incorrect API key"}}"#), "Incorrect API key");
        assert_eq!(error_message(r#"{"error":"model list is off"}"#), "model list is off");
        assert_eq!(error_message("  "), "no detail given");
        assert_eq!(error_message("Bad gateway"), "Bad gateway");
    }

    /// A stand-in for an OpenAI-compatible server that records what it was sent.
    async fn serve(router: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("http://{address}")
    }

    fn custom(provider: &str, url: String) -> Endpoint {
        Endpoint {
            provider: provider.into(),
            url,
            custom: true,
            variable: base_url_variable(provider).map(String::from),
        }
    }

    #[tokio::test]
    async fn an_openai_compatible_endpoint_is_asked_with_the_key() {
        let seen = Arc::new(Mutex::new(None::<String>));
        let record = seen.clone();
        let base = serve(Router::new().route(
            "/v1/models",
            get(move |headers: HeaderMap| {
                let record = record.clone();
                async move {
                    *record.lock().unwrap() = headers
                        .get("authorization")
                        .and_then(|value| value.to_str().ok())
                        .map(String::from);
                    Json(serde_json::json!({ "object": "list", "data": [
                        { "id": "qwen3-32b", "object": "model" },
                        { "id": "bge-m3-embed", "object": "model" }
                    ]}))
                }
            }),
        ))
        .await;
        let list = list_models_at(custom("openai", format!("{base}/v1")), "sk-local-test-key")
            .await
            .unwrap();
        assert_eq!(list.models, vec![ListedModel { id: "qwen3-32b".into(), name: None }]);
        assert_eq!(list.hidden, 1);
        assert_eq!(seen.lock().unwrap().as_deref(), Some("Bearer sk-local-test-key"));
    }

    #[tokio::test]
    async fn an_anthropic_compatible_endpoint_is_asked_its_way() {
        let seen = Arc::new(Mutex::new((None::<String>, None::<String>)));
        let record = seen.clone();
        let base = serve(Router::new().route(
            "/gateway/v1/models",
            get(move |headers: HeaderMap| {
                let record = record.clone();
                async move {
                    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).map(String::from);
                    *record.lock().unwrap() = (header("x-api-key"), header("anthropic-version"));
                    Json(serde_json::json!({ "data": [
                        { "id": "claude-sonnet-5-5", "display_name": "Claude Sonnet 5.5", "type": "model" }
                    ], "has_more": false }))
                }
            }),
        ))
        .await;
        let list = list_models_at(custom("anthropic", format!("{base}/gateway")), "gateway-key-123")
            .await
            .unwrap();
        assert_eq!(list.models[0].id, "claude-sonnet-5-5");
        let (key, version) = seen.lock().unwrap().clone();
        assert_eq!(key.as_deref(), Some("gateway-key-123"));
        assert_eq!(version.as_deref(), Some("2023-06-01"));
    }

    #[tokio::test]
    async fn a_refused_key_says_so_without_repeating_the_key() {
        let base = serve(Router::new().route(
            "/v1/models",
            get(|| async {
                (
                    axum::http::StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": { "message": "Incorrect API key provided: sk-wrong-key-999" } })),
                )
            }),
        ))
        .await;
        let error = list_models_at(custom("openai", format!("{base}/v1")), "sk-wrong-key-999")
            .await
            .unwrap_err();
        assert!(matches!(error, ModelsError::KeyRefused { status: 401, .. }), "{error:?}");
        let text = error.to_string();
        assert!(text.contains("refused the key"), "{text}");
        assert!(!text.contains("sk-wrong-key-999"), "{text}");
    }

    #[tokio::test]
    async fn an_endpoint_without_a_model_list_is_reported() {
        let base = serve(Router::new().route("/v1/models", get(|| async { "<html>gateway</html>" }))).await;
        let error = list_models_at(custom("openai", format!("{base}/v1")), "key-12345678")
            .await
            .unwrap_err();
        assert!(matches!(error, ModelsError::Unreadable { .. }), "{error:?}");

        let missing = serve(Router::new()).await;
        let error = list_models_at(custom("openai", format!("{missing}/v1")), "key-12345678")
            .await
            .unwrap_err();
        assert!(matches!(error, ModelsError::Failed { status: 404, .. }), "{error:?}");
    }

    #[tokio::test]
    async fn nothing_listening_is_unreachable() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        let error = list_models_at(custom("openai", format!("http://{address}/v1")), "key-12345678")
            .await
            .unwrap_err();
        assert!(matches!(error, ModelsError::Unreachable { .. }), "{error:?}");
        assert!(error.to_string().contains("nothing answered"), "{error}");
    }
}
