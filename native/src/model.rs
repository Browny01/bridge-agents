//! Model adapters. One streaming call in, one finished `Response` out.
//!
//! Supported wire formats: OpenAI Chat Completions (OpenAI, OpenRouter, Ollama, LM Studio,
//! llama.cpp, vLLM and other compatible servers), OpenAI Responses (including ChatGPT
//! subscription sign-in), Anthropic Messages, and a scripted mock.

use crate::config::{ProviderConfig, ProviderKind};
use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Arguments as a JSON string, exactly as the model produced them.
    pub args: String,
    /// A provider-native computer call: "computer" (Claude's computer toolset, `name` is the
    /// member such as `left_click`), "legacy" (the earlier Claude `computer` tool) or "openai"
    /// (an OpenAI `computer_call`, args `{actions, pending_safety_checks}`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolset: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    User {
        text: String,
        /// Images the user attached (filled in from the blob store just before a call).
        images: Vec<Image>,
    },
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
        /// Provider items replayed verbatim on later calls (encrypted reasoning).
        replay: Vec<Value>,
    },
    Tool {
        id: String,
        content: String,
        /// Screenshots attached to this result (the visual fallback); usually empty.
        images: Vec<Image>,
        /// Set for results of provider-native computer calls (see `ToolCall::toolset`).
        toolset: Option<String>,
        /// The call failed.
        error: bool,
    },
}

/// An image for the model: base64 data, filled in from the blob store just before a call.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub handle: String,
    pub mime: String,
    pub data: String,
}

impl Image {
    fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data)
    }
}

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// The provider's own computer-use tool, offered alongside `run`.
#[derive(Clone, Debug)]
pub struct ComputerTool {
    /// Screenshot size the model sees (its coordinates are in these pixels).
    pub width: u32,
    pub height: u32,
    /// "default" (Claude's computer toolset, OpenAI's `computer`) or a Claude tool version
    /// such as "computer_20251124".
    pub version: String,
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Usage {
    /// Uncached input tokens.
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    pub fn prompt_total(&self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }
}

pub struct Request<'a> {
    /// System prompt blocks. The first block is the stable, cacheable prefix.
    pub system: &'a [String],
    pub messages: &'a [Msg],
    pub tools: &'a [ToolDef],
    pub model: &'a str,
    pub max_tokens: u32,
    /// Runtime home, for provider sign-in state.
    pub home: &'a std::path::Path,
    /// Stable key that lets providers route repeat prefixes to the same cache.
    pub cache_key: &'a str,
    /// Reasoning effort for models that support it (`low`, `medium`, `high`).
    pub effort: Option<&'a str>,
    /// The provider-native computer tool, when the model profile enables it.
    pub computer: Option<ComputerTool>,
}

#[derive(Debug, Default, Clone)]
pub struct Response {
    pub text: String,
    pub calls: Vec<ToolCall>,
    pub usage: Usage,
    pub stop: String,
    pub replay: Vec<Value>,
}

pub async fn complete(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    complete_step(None, provider, req, on_text).await
}

pub async fn complete_step(
    engine: Option<&crate::engine::Engine>,
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    // A cut-off or malformed tool call is not rejected here. The engine returns it to the model
    // as a tool error so the model can retry, exactly as it did before built-in providers.
    match provider.kind {
        ProviderKind::Openai => openai(provider, req, on_text).await,
        ProviderKind::Anthropic => anthropic(provider, req, on_text).await,
        ProviderKind::Responses => responses(provider, req, on_text).await,
        ProviderKind::Cli => {
            let out = crate::providers::cli::complete(
                engine.context("CLI requests require the Native engine sandbox")?,
                &provider.id,
                req,
            )
            .await?;
            on_text(&out.text);
            Ok(out)
        }
        ProviderKind::Mock => {
            let (resp, delay) = mock(provider, req, on_text)?;
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            Ok(resp)
        }
    }
}

fn api_key(provider: &ProviderConfig, home: &std::path::Path) -> Result<Option<String>> {
    let key = crate::providers::credential(home, provider)?.0;
    if key.is_none()
        && let Some(var) = &provider.api_key_env
    {
        bail!("Add a key in Settings → Providers or set {var}");
    }
    Ok(key)
}

/// One client for all model calls, so steps reuse warm connections instead of paying a new
/// TCP and TLS handshake each time (about 0.2 s to a distant provider). Connections belong to
/// the async runtime that opened them, so there is one client per runtime (the service has one).
fn client() -> Result<reqwest::Client> {
    static CLIENTS: std::sync::Mutex<Vec<(tokio::runtime::Id, reqwest::Client)>> =
        std::sync::Mutex::new(Vec::new());
    let id = tokio::runtime::Handle::current().id();
    let mut clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, c)) = clients.iter().find(|(r, _)| *r == id) {
        return Ok(c.clone());
    }
    let c = reqwest::Client::builder()
        .user_agent(concat!("bridge-native/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(20))
        .tcp_keepalive(std::time::Duration::from_secs(30))
        .build()
        .context("Cannot initialize the model client. Check the system CA certificates")?;
    clients.push((id, c.clone()));
    Ok(c)
}

/// A stream that sends nothing for this long has stalled.
const STALL: std::time::Duration = std::time::Duration::from_secs(180);

/// The next chunk of a model stream, or an error if the provider went quiet.
async fn next_chunk<S: futures_util::Stream + Unpin>(stream: &mut S) -> Result<Option<S::Item>> {
    tokio::time::timeout(STALL, stream.next())
        .await
        .map_err(|_| anyhow::anyhow!("the model stopped responding for {} s", STALL.as_secs()))
}

/// Statuses worth another try: rate limits, overload and gateway errors.
fn transient(status: reqwest::StatusCode) -> bool {
    matches!(
        status.as_u16(),
        408 | 409 | 425 | 429 | 500 | 502 | 503 | 504 | 520..=529
    )
}

/// How long to wait before try `n` (0-based): the server's `retry-after` if it gave one (up to
/// a minute), else 1, 2, 4 s.
fn retry_delay(n: u32, retry_after: Option<&str>) -> std::time::Duration {
    retry_after
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(|s| std::time::Duration::from_secs_f64(s.min(60.0)))
        .unwrap_or(std::time::Duration::from_secs(1 << n.min(5)))
}

/// Splits a byte stream of server-sent events into `data:` payloads.
struct Sse {
    buf: Vec<u8>,
}

impl Sse {
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(data) = line.strip_prefix("data:") {
                out.push(data.trim_start().to_string());
            }
        }
        out
    }
}

/// The credentials a request carries (credential headers and key query parameters), so an
/// error body that echoes one back can be scrubbed whatever shape the provider gave it.
fn request_secrets(builder: &reqwest::RequestBuilder) -> Vec<String> {
    let Some(req) = builder.try_clone().and_then(|b| b.build().ok()) else {
        return vec![];
    };
    let mut out = vec![];
    for (name, value) in req.headers() {
        let name = name.as_str();
        if value.is_sensitive()
            || name == "authorization"
            || name == "x-api-key"
            || name.ends_with("api-key")
        {
            let value = value.to_str().unwrap_or_default().trim();
            out.push(value.to_string());
            // Without the scheme: `Bearer abc` is often echoed as just `abc`.
            if let Some((_, token)) = value.split_once(' ') {
                out.push(token.trim().to_string());
            }
        }
    }
    for (name, value) in req.url().query_pairs() {
        if name.to_ascii_lowercase().contains("key") || name.to_ascii_lowercase().contains("token")
        {
            out.push(value.into_owned());
        }
    }
    out
}

/// Sends a model request. Connection failures, rate limits and overload are tried again up
/// to 3 more times with backoff; nothing has streamed yet, so a retry is invisible.
async fn send(builder: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    const RETRIES: u32 = 3;
    let secrets = request_secrets(&builder);
    let mut n = 0;
    loop {
        let attempt = builder
            .try_clone()
            .context("model request can't be retried")?;
        let (wait, error) = match attempt.send().await {
            Ok(resp) if resp.status().is_success() => return Ok(resp),
            Ok(resp) => {
                let status = resp.status();
                let after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .map(String::from);
                let body = resp.text().await.unwrap_or_default();
                let body = crate::providers::redact_with(&body, &secrets);
                let error = if body.is_empty() {
                    anyhow::anyhow!("model API returned {status}")
                } else {
                    anyhow::anyhow!("model API returned {status}: {body}")
                };
                if !transient(status) {
                    return Err(error);
                }
                (retry_delay(n, after.as_deref()), error)
            }
            Err(e) if e.is_connect() || e.is_timeout() || e.is_request() => (
                retry_delay(n, None),
                anyhow::Error::new(e).context("model request failed to send"),
            ),
            Err(e) => return Err(anyhow::Error::new(e).context("model request failed to send")),
        };
        if n >= RETRIES {
            return Err(error.context(format!("gave up after {} tries", n + 1)));
        }
        tokio::time::sleep(wait).await;
        n += 1;
    }
}

// ---------------- OpenAI Chat Completions ----------------

fn openai_messages(req: &Request) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": req.system.join("\n\n")})];
    let mut pending: Vec<Value> = Vec::new();
    let flush = |out: &mut Vec<Value>, pending: &mut Vec<Value>| {
        if !pending.is_empty() {
            let mut content =
                vec![json!({"type": "text", "text": "Screenshot from the step above."})];
            content.append(pending);
            out.push(json!({"role": "user", "content": content}));
        }
    };
    for m in req.messages {
        if !matches!(m, Msg::Tool { .. }) {
            flush(&mut out, &mut pending);
        }
        out.push(match m {
            Msg::User { text, images } => {
                let shown: Vec<Value> = images.iter().filter(|i| !i.data.is_empty()).map(|i| json!({"type": "image_url", "image_url": {"url": i.data_url()}})).collect();
                if shown.is_empty() {
                    json!({"role": "user", "content": text})
                } else {
                    let mut content = vec![json!({"type": "text", "text": text})];
                    content.extend(shown);
                    json!({"role": "user", "content": content})
                }
            }
            Msg::Assistant { text, calls, .. } => {
                let mut v = json!({"role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) }});
                if !calls.is_empty() {
                    v["tool_calls"] = calls
                        .iter()
                        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args}}))
                        .collect();
                }
                v
            }
            Msg::Tool {
                id,
                content,
                images,
                ..
            } => {
                pending.extend(images.iter().filter(|i| !i.data.is_empty()).map(|i| json!({"type": "image_url", "image_url": {"url": i.data_url()}})));
                json!({"role": "tool", "tool_call_id": id, "content": content})
            }
        });
    }
    flush(&mut out, &mut pending);
    out
}

async fn openai(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    let base = provider
        .base_url
        .clone()
        .unwrap_or_else(|| "https://api.openai.com/v1".into());
    let mut body = json!({
        "model": req.model,
        "stream": true,
        "stream_options": {"include_usage": true},
        "max_tokens": req.max_tokens,
        "messages": openai_messages(&req),
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
            .collect();
    }
    let mut builder = client()?
        .post(format!("{}/chat/completions", base.trim_end_matches('/')))
        .json(&body);
    if let Some(key) = api_key(provider, req.home)? {
        builder = builder.bearer_auth(key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    let mut calls: BTreeMap<u64, ToolCall> = BTreeMap::new();
    while let Some(chunk) = next_chunk(&mut stream).await? {
        for data in sse.push(&chunk.context("model stream interrupted")?) {
            if data == "[DONE]" {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            if v.get("error").is_some() {
                bail!("Model stream failed");
            }
            if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
                let prompt = u["prompt_tokens"].as_u64().unwrap_or(0);
                let cached = u["prompt_tokens_details"]["cached_tokens"]
                    .as_u64()
                    .unwrap_or(0);
                out.usage = Usage {
                    input: prompt.saturating_sub(cached),
                    output: u["completion_tokens"].as_u64().unwrap_or(0),
                    cache_read: cached,
                    cache_write: 0,
                };
            }
            let Some(choice) = v["choices"].get(0) else {
                continue;
            };
            if let Some(reason) = choice["finish_reason"].as_str() {
                out.stop = reason.into();
            }
            let delta = &choice["delta"];
            if let Some(t) = delta["content"].as_str().filter(|t| !t.is_empty()) {
                out.text.push_str(t);
                on_text(t);
            }
            if let Some(list) = delta["tool_calls"].as_array() {
                for tc in list {
                    let index = tc["index"].as_u64().unwrap_or(calls.len() as u64);
                    let entry = calls.entry(index).or_default();
                    if let Some(id) = tc["id"].as_str() {
                        entry.id = id.into();
                    }
                    if let Some(n) = tc["function"]["name"].as_str() {
                        entry.name.push_str(n);
                    }
                    if let Some(a) = tc["function"]["arguments"].as_str() {
                        entry.args.push_str(a);
                    }
                }
            }
        }
    }
    out.calls = calls
        .into_values()
        .enumerate()
        .map(|(i, mut c)| {
            if c.id.is_empty() {
                c.id = format!("call_{i}_{}", uuid::Uuid::new_v4().simple());
            }
            c
        })
        .collect();
    Ok(out)
}

// ---------------- OpenAI Responses ----------------

const CHATGPT_BASE: &str = "https://chatgpt.com/backend-api/codex";

fn responses_input(req: &Request) -> Vec<Value> {
    let mut out = Vec::new();
    for m in req.messages {
        match m {
            Msg::User { text, images } => {
                let mut content = vec![json!({"type": "input_text", "text": text})];
                content.extend(
                    images
                        .iter()
                        .filter(|i| !i.data.is_empty())
                        .map(|i| json!({"type": "input_image", "image_url": i.data_url()})),
                );
                out.push(json!({"type": "message", "role": "user", "content": content}));
            }
            Msg::Assistant {
                text,
                calls,
                replay,
            } => {
                out.extend(replay.iter().cloned());
                if !text.is_empty() {
                    out.push(json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": text}]}));
                }
                for c in calls {
                    if c.toolset.as_deref() == Some("openai") {
                        let a: Value = serde_json::from_str(&c.args).unwrap_or(json!({}));
                        out.push(json!({"type": "computer_call", "call_id": c.id, "actions": a["actions"], "pending_safety_checks": a.get("pending_safety_checks").cloned().unwrap_or(json!([])), "status": "completed"}));
                        continue;
                    }
                    out.push(json!({"type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.args}));
                }
            }
            Msg::Tool {
                id,
                content,
                images,
                toolset,
                error,
            } => {
                if toolset.as_deref() == Some("openai") {
                    // The computer call's output is the screenshot after its actions.
                    if let Some(img) = images.iter().find(|i| !i.data.is_empty()) {
                        let mut o = json!({"type": "computer_call_output", "call_id": id, "output": {"type": "computer_screenshot", "image_url": img.data_url(), "detail": "original"}});
                        if let Some(acks) = content
                            .strip_prefix("[acknowledged] ")
                            .and_then(|t| t.lines().next())
                            .and_then(|t| serde_json::from_str::<Value>(t).ok())
                        {
                            o["acknowledged_safety_checks"] = acks;
                        }
                        out.push(o);
                    } else {
                        out.push(json!({"type": "computer_call_output", "call_id": id, "output": {"type": "computer_screenshot", "image_url": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII="}}));
                    }
                    let text: String = content
                        .lines()
                        .filter(|l| !l.starts_with("[acknowledged] "))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if *error || !text.trim().is_empty() {
                        out.push(json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": if text.trim().is_empty() { "The computer action failed.".to_string() } else { text }}]}));
                    }
                    continue;
                }
                out.push(json!({"type": "function_call_output", "call_id": id, "output": content}));
                let parts: Vec<Value> = images
                    .iter()
                    .filter(|i| !i.data.is_empty())
                    .map(|i| json!({"type": "input_image", "image_url": i.data_url()}))
                    .collect();
                if !parts.is_empty() {
                    let mut content = vec![
                        json!({"type": "input_text", "text": "Screenshot from the step above."}),
                    ];
                    content.extend(parts);
                    out.push(json!({"type": "message", "role": "user", "content": content}));
                }
            }
        }
    }
    out
}

async fn responses(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    let chatgpt = provider.auth.as_deref() == Some("chatgpt");
    let base = provider.base_url.clone().unwrap_or_else(|| {
        if chatgpt {
            CHATGPT_BASE.into()
        } else {
            "https://api.openai.com/v1".into()
        }
    });
    let mut body = json!({
        "model": req.model,
        "instructions": req.system.join("\n\n"),
        "input": responses_input(&req),
        "tool_choice": "auto",
        "parallel_tool_calls": true,
        "stream": true,
        "store": false,
        "include": ["reasoning.encrypted_content"],
        "prompt_cache_key": req.cache_key,
    });
    if let Some(effort) = req.effort {
        body["reasoning"] = json!({"effort": effort, "summary": "auto"});
    }
    if !chatgpt {
        body["max_output_tokens"] = json!(req.max_tokens);
    }
    if !req.tools.is_empty() {
        let mut tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.schema, "strict": false}))
            .collect();
        // The ChatGPT subscription backend refuses the computer tool ("Unsupported tool type"),
        // so there the model uses desktop.* through `run` instead.
        if req.computer.is_some() && !chatgpt {
            tools.push(json!({"type": "computer"}));
        }
        body["tools"] = json!(tools);
    }
    let mut builder = client()?
        .post(format!("{}/responses", base.trim_end_matches('/')))
        .json(&body);
    if chatgpt {
        let cred = crate::auth::chatgpt(req.home).await?;
        builder = builder
            .bearer_auth(cred.access_token)
            .header("originator", "bridge-native")
            .header(
                "User-Agent",
                concat!("BridgeNative/", env!("CARGO_PKG_VERSION")),
            )
            .header("session_id", req.cache_key);
        if let Some(account) = cred.account_id {
            builder = builder.header("ChatGPT-Account-ID", account);
        }
    } else if let Some(key) = api_key(provider, req.home)? {
        builder = builder.bearer_auth(key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    while let Some(chunk) = next_chunk(&mut stream).await? {
        for data in sse.push(&chunk.context("model stream interrupted")?) {
            let Ok(v) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            match v["type"].as_str().unwrap_or("") {
                "response.output_text.delta" => {
                    let t = v["delta"].as_str().unwrap_or("");
                    out.text.push_str(t);
                    on_text(t);
                }
                "response.output_item.done" => {
                    let item = &v["item"];
                    match item["type"].as_str().unwrap_or("") {
                        "function_call" => out.calls.push(ToolCall {
                            id: item["call_id"].as_str().unwrap_or_default().into(),
                            name: item["name"].as_str().unwrap_or_default().into(),
                            args: item["arguments"].as_str().unwrap_or("{}").into(),
                            toolset: None,
                        }),
                        "computer_call" => {
                            let actions = match item.get("actions") {
                                Some(a) if a.is_array() => a.clone(),
                                _ => json!([item["action"].clone()]),
                            };
                            out.calls.push(ToolCall {
                                id: item["call_id"].as_str().unwrap_or_default().into(),
                                name: "computer".into(),
                                args: json!({"actions": actions, "pending_safety_checks": item.get("pending_safety_checks").cloned().unwrap_or(json!([]))}).to_string(),
                                toolset: Some("openai".into()),
                            })
                        }
                        "reasoning"
                            if item.get("encrypted_content").is_some_and(|e| e.is_string()) =>
                        {
                            let mut kept = item.clone();
                            if let Some(o) = kept.as_object_mut() {
                                o.remove("id"); // ids are not valid across requests when store=false
                            }
                            out.replay.push(kept);
                        }
                        _ => {}
                    }
                }
                "response.completed" | "response.incomplete" => {
                    let u = &v["response"]["usage"];
                    let cached = u["input_tokens_details"]["cached_tokens"]
                        .as_u64()
                        .unwrap_or(0);
                    out.usage = Usage {
                        input: u["input_tokens"]
                            .as_u64()
                            .unwrap_or(0)
                            .saturating_sub(cached),
                        output: u["output_tokens"].as_u64().unwrap_or(0),
                        cache_read: cached,
                        cache_write: 0,
                    };
                    out.stop = v["response"]["status"]
                        .as_str()
                        .unwrap_or("completed")
                        .into();
                }
                "response.failed" | "error" => {
                    bail!("Model stream failed");
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

// ---------------- Anthropic Messages ----------------

fn anthropic_messages(req: &Request) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut push = |role: &str, block: Value| {
        if let Some(last) = out.last_mut()
            && last["role"] == role
        {
            last["content"].as_array_mut().unwrap().push(block);
            return;
        }
        out.push(json!({"role": role, "content": [block]}));
    };
    for m in req.messages {
        match m {
            Msg::User { text, images } => {
                for i in images.iter().filter(|i| !i.data.is_empty()) {
                    push(
                        "user",
                        json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data}}),
                    );
                }
                push("user", json!({"type": "text", "text": text}))
            }
            Msg::Assistant { text, calls, .. } => {
                if !text.is_empty() {
                    push("assistant", json!({"type": "text", "text": text}));
                }
                for c in calls {
                    let input: Value = serde_json::from_str(&c.args).unwrap_or(json!({}));
                    let mut block =
                        json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input});
                    if c.toolset.as_deref() == Some("computer") {
                        block["toolset_name"] = json!("computer");
                    }
                    push("assistant", block);
                }
            }
            Msg::Tool {
                id,
                content,
                images,
                toolset,
                error,
            } => {
                let mut blocks = Vec::new();
                if !content.is_empty() || images.iter().all(|i| i.data.is_empty()) {
                    blocks.push(json!({"type": "text", "text": if content.is_empty() { "OK" } else { content.as_str() }}));
                }
                blocks.extend(images.iter().filter(|i| !i.data.is_empty()).map(|i| {
                    json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data}})
                }));
                let mut result =
                    json!({"type": "tool_result", "tool_use_id": id, "content": blocks});
                if toolset.as_deref() == Some("computer") {
                    result["toolset_name"] = json!("computer");
                }
                if *error && toolset.is_some() {
                    result["is_error"] = json!(true);
                }
                push("user", result)
            }
        }
    }
    // Cache everything up to the newest message, so the next call reads it from cache.
    if let Some(last) = out.last_mut()
        && let Some(block) = last["content"].as_array_mut().and_then(|b| b.last_mut())
    {
        block["cache_control"] = json!({"type": "ephemeral"});
    }
    out
}

/// Tool definitions for Anthropic, with the computer toolset (or the earlier `computer` tool and
/// its beta header) when the model profile enables it.
fn anthropic_tools(req: &Request) -> (Vec<Value>, Option<&'static str>) {
    let mut beta = None;
    let mut tools: Vec<Value> = req
        .tools
        .iter()
        .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}))
        .collect();
    if let Some(c) = &req.computer {
        match c.version.as_str() {
            "default" | "computer_toolset_20260801" => {
                tools.push(json!({"type": "computer_toolset_20260801"}))
            }
            v => {
                // The earlier single `computer` tool (beta), for models without the toolset.
                tools.push(json!({"type": v, "name": "computer", "display_width_px": c.width, "display_height_px": c.height}));
                beta = Some(match v {
                    "computer_20250124" => "computer-use-2025-01-24",
                    _ => "computer-use-2025-11-24",
                });
            }
        }
    }
    (tools, beta)
}

async fn anthropic(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    let base = provider
        .base_url
        .clone()
        .unwrap_or_else(|| "https://api.anthropic.com".into());
    let system: Vec<Value> = req
        .system
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let mut b = json!({"type": "text", "text": s});
            if i == 0 {
                b["cache_control"] = json!({"type": "ephemeral"});
            }
            b
        })
        .collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "stream": true,
        "system": system,
        "messages": anthropic_messages(&req),
    });
    if let Some(effort) = req.effort {
        body["output_config"] = json!({ "effort": effort });
    }
    let (tools, beta) = anthropic_tools(&req);
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    let mut builder = client()?
        .post(format!("{}/v1/messages", base.trim_end_matches('/')))
        .header("anthropic-version", "2023-06-01")
        .json(&body);
    if let Some(b) = beta {
        builder = builder.header("anthropic-beta", b);
    }
    if let Some(key) = api_key(provider, req.home)? {
        builder = builder.header("x-api-key", key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    let mut blocks: BTreeMap<u64, ToolCall> = BTreeMap::new();
    while let Some(chunk) = next_chunk(&mut stream).await? {
        for data in sse.push(&chunk.context("model stream interrupted")?) {
            let Ok(v) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            match v["type"].as_str().unwrap_or("") {
                "message_start" => {
                    let u = &v["message"]["usage"];
                    out.usage.input = u["input_tokens"].as_u64().unwrap_or(0);
                    out.usage.cache_read = u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                    out.usage.cache_write = u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                }
                "content_block_start" => {
                    let b = &v["content_block"];
                    if b["type"] == "tool_use" {
                        let name = b["name"].as_str().unwrap_or_default();
                        let toolset = if b["toolset_name"].is_string() {
                            b["toolset_name"].as_str().map(String::from)
                        } else if name == "computer" && req.computer.is_some() {
                            Some("legacy".into())
                        } else {
                            None
                        };
                        blocks.insert(
                            v["index"].as_u64().unwrap_or(0),
                            ToolCall {
                                id: b["id"].as_str().unwrap_or_default().into(),
                                name: name.into(),
                                args: String::new(),
                                toolset,
                            },
                        );
                    }
                }
                "content_block_delta" => {
                    let d = &v["delta"];
                    match d["type"].as_str().unwrap_or("") {
                        "text_delta" => {
                            let t = d["text"].as_str().unwrap_or("");
                            out.text.push_str(t);
                            on_text(t);
                        }
                        "input_json_delta" => {
                            if let Some(c) = blocks.get_mut(&v["index"].as_u64().unwrap_or(0)) {
                                c.args.push_str(d["partial_json"].as_str().unwrap_or(""));
                            }
                        }
                        _ => {}
                    }
                }
                "message_delta" => {
                    if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                        out.usage.output = n;
                    }
                    if let Some(s) = v["delta"]["stop_reason"].as_str() {
                        out.stop = s.into();
                    }
                }
                "error" => bail!("Model stream failed"),
                _ => {}
            }
        }
    }
    out.calls = blocks
        .into_values()
        .map(|mut c| {
            if c.args.trim().is_empty() {
                c.args = "{}".into();
            }
            c
        })
        .collect();
    Ok(out)
}

// ---------------- Mock ----------------

/// Scripted model for tests: `base_url` is a JSON file holding a list of steps, each
/// `{"text": "..."}` and/or `{"code": "..."}`. Step N answers the Nth assistant turn.
/// `{"error": "..."}` fails the call; `"delay_ms"` makes it take that long. Returns the delay.
fn mock(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<(Response, u64)> {
    let path = provider
        .base_url
        .as_deref()
        .context("mock provider needs base_url = path to a JSON script")?;
    // A list of steps, or {"default": [...], "<text>": [...]}: the list whose key appears in
    // the conversation's first message (so sub-agents and other agents can have scripts too).
    let script: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    // Tests that create `<script>.log` get one JSON line per request (system blocks, messages).
    let log = format!("{path}.log");
    if std::path::Path::new(&log).exists() {
        use std::io::Write as _;
        let line = json!({
            "system": req.system,
            "messages": req.messages.iter().map(|m| format!("{m:?}")).collect::<Vec<_>>(),
            "max_tokens": req.max_tokens,
            "model": req.model,
            "effort": req.effort,
        });
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(&log) {
            let _ = writeln!(f, "{line}");
        }
    }
    let first = req
        .messages
        .iter()
        .find_map(|m| match m {
            Msg::User { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .unwrap_or("");
    let steps: Vec<Value> = match script {
        Value::Array(a) => a,
        Value::Object(o) => o
            .iter()
            .find(|(k, _)| k.as_str() != "default" && first.contains(k.as_str()))
            .map(|(_, v)| v.clone())
            .or_else(|| o.get("default").cloned())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default(),
        _ => vec![],
    };
    let n = req
        .messages
        .iter()
        .filter(|m| matches!(m, Msg::Assistant { .. }))
        .count();
    let step = steps.get(n).cloned().unwrap_or(json!({"text": "Done."}));
    if let Some(e) = step["error"].as_str() {
        bail!("mock provider error: {e}");
    }
    let delay = step["delay_ms"].as_u64().unwrap_or(0);
    let mut out = Response {
        stop: "end_turn".into(),
        ..Default::default()
    };
    if let Some(t) = step["text"].as_str() {
        // "{images}": how many images the last user message showed (for tests).
        let seen = req.messages.iter().rev().find_map(|m| match m {
            Msg::User { images, .. } => Some(images.iter().filter(|i| !i.data.is_empty()).count()),
            _ => None,
        });
        out.text = t.replace("{images}", &seen.unwrap_or(0).to_string());
        on_text(&out.text);
    }
    if let Some(code) = step["code"].as_str() {
        out.calls.push(ToolCall {
            id: format!("mock_{n}"),
            name: "run".into(),
            args: json!({"code": code}).to_string(),
            toolset: None,
        });
    }
    // {"computer": [{"name": "left_click", "input": {...}}, ...]}: Claude toolset calls.
    if let Some(list) = step["computer"].as_array() {
        for (i, c) in list.iter().enumerate() {
            out.calls.push(ToolCall {
                id: format!("mock_{n}_{i}"),
                name: c["name"].as_str().unwrap_or("screenshot").into(),
                args: c["input"].to_string(),
                toolset: Some(c["toolset"].as_str().unwrap_or("computer").into()),
            });
        }
    }
    let chars: usize = req.system.iter().map(|s| s.len()).sum::<usize>()
        + req
            .messages
            .iter()
            .map(|m| format!("{m:?}").len())
            .sum::<usize>();
    out.usage = Usage {
        input: (chars / 4) as u64,
        output: (out.text.len() / 4) as u64 + 10,
        ..Default::default()
    };
    Ok((out, delay))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_credentials_are_collected_for_redaction() {
        let client = reqwest::Client::new();
        let mut key = reqwest::header::HeaderValue::from_static("Bearer tok-abc-123");
        key.set_sensitive(true);
        let b = client
            .post("https://api.example.com/v1/chat?key=urlkey-456&alt=json")
            .header("authorization", key)
            .header("x-api-key", "xkey-789")
            .header("content-type", "application/json");
        let secrets = request_secrets(&b);
        for want in [
            "Bearer tok-abc-123",
            "tok-abc-123",
            "xkey-789",
            "urlkey-456",
        ] {
            assert!(secrets.iter().any(|s| s == want), "{want} in {secrets:?}");
        }
        assert!(!secrets.iter().any(|s| s.contains("json") || s == "json"));
    }

    #[test]
    fn sse_splits_lines_across_chunks() {
        let mut s = Sse { buf: Vec::new() };
        assert!(s.push(b"data: {\"a\"").is_empty());
        assert_eq!(
            s.push(b":1}\n\ndata: [DONE]\n"),
            vec!["{\"a\":1}", "[DONE]"]
        );
    }

    #[test]
    fn anthropic_merges_tool_results_into_one_user_turn() {
        let msgs = vec![
            Msg::User {
                text: "hi".into(),
                images: vec![],
            },
            Msg::Assistant {
                text: "".into(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "run".into(),
                        args: "{}".into(),
                        toolset: None,
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "run".into(),
                        args: "{}".into(),
                        toolset: None,
                    },
                ],
                replay: vec![],
            },
            Msg::Tool {
                id: "a".into(),
                content: "1".into(),
                images: vec![],
                toolset: None,
                error: false,
            },
            Msg::Tool {
                id: "b".into(),
                content: "2".into(),
                images: vec![],
                toolset: None,
                error: false,
            },
        ];
        let req = Request {
            system: &[],
            messages: &msgs,
            tools: &[],
            model: "m",
            max_tokens: 1,
            home: std::path::Path::new("/tmp"),
            cache_key: "k",
            effort: None,
            computer: None,
        };
        let out = anthropic_messages(&req);
        assert_eq!(out.len(), 3);
        assert_eq!(out[2]["content"].as_array().unwrap().len(), 2);
        assert!(out[2]["content"][1]["cache_control"].is_object());
    }

    #[test]
    fn responses_input_replays_reasoning_and_pairs_calls() {
        let msgs = vec![
            Msg::User {
                text: "hi".into(),
                images: vec![],
            },
            Msg::Assistant {
                text: "Checking.".into(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "run".into(),
                    args: "{\"code\":\"1\"}".into(),
                    toolset: None,
                }],
                replay: vec![
                    json!({"type": "reasoning", "encrypted_content": "xyz", "summary": []}),
                ],
            },
            Msg::Tool {
                id: "c1".into(),
                content: "1".into(),
                images: vec![],
                toolset: None,
                error: false,
            },
        ];
        let req = Request {
            system: &["sys".into()],
            messages: &msgs,
            tools: &[],
            model: "m",
            max_tokens: 1,
            home: std::path::Path::new("/tmp"),
            cache_key: "k",
            effort: None,
            computer: None,
        };
        let items = responses_input(&req);
        let kinds: Vec<&str> = items.iter().map(|i| i["type"].as_str().unwrap()).collect();
        assert_eq!(
            kinds,
            [
                "message",
                "reasoning",
                "message",
                "function_call",
                "function_call_output"
            ]
        );
        assert_eq!(items[3]["call_id"], "c1");
        assert_eq!(items[4]["output"], "1");
    }

    #[test]
    fn computer_tools_use_each_providers_own_format() {
        let img = Image {
            handle: "h".into(),
            mime: "image/jpeg".into(),
            data: "QUJD".into(),
        };
        let messages = vec![
            Msg::User {
                text: "open it".into(),
                images: vec![],
            },
            Msg::Assistant {
                text: String::new(),
                calls: vec![
                    ToolCall {
                        id: "t1".into(),
                        name: "screenshot".into(),
                        args: "{}".into(),
                        toolset: Some("computer".into()),
                    },
                    ToolCall {
                        id: "t2".into(),
                        name: "left_click".into(),
                        args: r#"{"coordinate":[5,6]}"#.into(),
                        toolset: Some("computer".into()),
                    },
                ],
                replay: vec![],
            },
            Msg::Tool {
                id: "t1".into(),
                content: String::new(),
                images: vec![img.clone()],
                toolset: Some("computer".into()),
                error: false,
            },
            Msg::Tool {
                id: "t2".into(),
                content: "Error: covered".into(),
                images: vec![],
                toolset: Some("computer".into()),
                error: true,
            },
        ];
        let system = vec!["s".to_string()];
        let tools = vec![ToolDef {
            name: "run".into(),
            description: "d".into(),
            schema: json!({}),
        }];
        let mk = |computer: Option<ComputerTool>| Request {
            system: &system,
            messages: &messages,
            tools: &tools,
            model: "m",
            max_tokens: 10,
            home: std::path::Path::new("/tmp"),
            cache_key: "k",
            effort: None,
            computer,
        };
        // Claude: one toolset entry, member calls echo toolset_name both ways.
        let req = mk(Some(ComputerTool {
            width: 1280,
            height: 800,
            version: "default".into(),
        }));
        let (defs, beta) = anthropic_tools(&req);
        assert_eq!(defs[1], json!({"type": "computer_toolset_20260801"}));
        assert!(beta.is_none());
        let m = anthropic_messages(&req);
        assert_eq!(m[1]["content"][0]["toolset_name"], "computer");
        assert_eq!(m[1]["content"][1]["name"], "left_click");
        let results = m[2]["content"].as_array().unwrap();
        assert_eq!(results[0]["toolset_name"], "computer");
        assert_eq!(
            results[0]["content"][0]["type"], "image",
            "no empty text block"
        );
        assert_eq!(results[1]["is_error"], true);
        // The earlier tool, for models that only take it.
        let legacy = mk(Some(ComputerTool {
            width: 1024,
            height: 768,
            version: "computer_20251124".into(),
        }));
        let (defs, beta) = anthropic_tools(&legacy);
        assert_eq!(defs[1]["display_width_px"], 1024);
        assert_eq!(beta, Some("computer-use-2025-11-24"));

        // OpenAI Responses: a computer_call and its screenshot output.
        let openai = vec![
            Msg::Assistant {
                text: String::new(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "computer".into(),
                    args: json!({"actions": [{"type": "click", "x": 1, "y": 2}], "pending_safety_checks": []}).to_string(),
                    toolset: Some("openai".into()),
                }],
                replay: vec![],
            },
            Msg::Tool {
                id: "c1".into(),
                content: "✗ covered".into(),
                images: vec![img],
                toolset: Some("openai".into()),
                error: true,
            },
        ];
        let req = Request {
            messages: &openai,
            ..mk(Some(ComputerTool {
                width: 1280,
                height: 800,
                version: "default".into(),
            }))
        };
        let input = responses_input(&req);
        assert_eq!(input[0]["type"], "computer_call");
        assert_eq!(input[0]["actions"][0]["type"], "click");
        assert_eq!(input[1]["type"], "computer_call_output");
        assert_eq!(input[1]["output"]["type"], "computer_screenshot");
        assert!(
            input[1]["output"]["image_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
        assert_eq!(input[2]["role"], "user", "a failure is explained in text");
    }

    #[test]
    fn screenshots_reach_every_adapter_without_breaking_tool_pairing() {
        let img = Image {
            handle: "h:1".into(),
            mime: "image/jpeg".into(),
            data: "QUJD".into(),
        };
        let msgs = vec![
            Msg::User {
                text: "look".into(),
                images: vec![],
            },
            Msg::Assistant {
                text: String::new(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "run".into(),
                        args: "{}".into(),
                        toolset: None,
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "run".into(),
                        args: "{}".into(),
                        toolset: None,
                    },
                ],
                replay: vec![],
            },
            Msg::Tool {
                id: "a".into(),
                content: "shot".into(),
                images: vec![img],
                toolset: None,
                error: false,
            },
            Msg::Tool {
                id: "b".into(),
                content: "2".into(),
                images: vec![],
                toolset: None,
                error: false,
            },
        ];
        let req = Request {
            system: &[],
            messages: &msgs,
            tools: &[],
            model: "m",
            max_tokens: 1,
            home: std::path::Path::new("/tmp"),
            cache_key: "k",
            effort: None,
            computer: None,
        };
        // Chat Completions: both tool messages first, then one user message with the image.
        let chat = openai_messages(&req);
        let roles: Vec<&str> = chat.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(&roles[roles.len() - 3..], ["tool", "tool", "user"]);
        assert!(
            chat.last().unwrap()["content"][1]["image_url"]["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,QUJD")
        );
        // Responses: an input_image message after the call's output.
        let resp = responses_input(&req);
        assert!(
            resp.iter()
                .any(|i| i["content"][1]["type"] == "input_image")
        );
        // Anthropic: an image block inside the tool result.
        let anth = anthropic_messages(&req);
        let blocks = anth.last().unwrap()["content"].as_array().unwrap();
        assert_eq!(blocks[0]["content"][1]["type"], "image");
        assert_eq!(blocks[0]["content"][1]["source"]["data"], "QUJD");
    }
}
