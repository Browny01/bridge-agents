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

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Arguments as a JSON string, exactly as the model produced them.
    pub args: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    User(String),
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
    match provider.kind {
        ProviderKind::Openai => openai(provider, req, on_text).await,
        ProviderKind::Anthropic => anthropic(provider, req, on_text).await,
        ProviderKind::Responses => responses(provider, req, on_text).await,
        ProviderKind::Mock => mock(provider, req, on_text),
    }
}

fn api_key(provider: &ProviderConfig) -> Result<Option<String>> {
    match &provider.api_key_env {
        None => Ok(None),
        Some(var) => match std::env::var(var) {
            Ok(v) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
            _ => bail!("set {var} in the environment of the Bridge Native service"),
        },
    }
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("bridge-native/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(20))
        .build()
        .expect("http client")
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

async fn send(builder: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    let resp = builder
        .send()
        .await
        .context("model request failed to send")?;
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!(
            "model API returned {status}: {}",
            body.chars().take(800).collect::<String>()
        );
    }
    Ok(resp)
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
            Msg::User(t) => json!({"role": "user", "content": t}),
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
            Msg::Tool { id, content, images } => {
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
    let mut builder = client()
        .post(format!("{}/chat/completions", base.trim_end_matches('/')))
        .json(&body);
    if let Some(key) = api_key(provider)? {
        builder = builder.bearer_auth(key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    let mut calls: BTreeMap<u64, ToolCall> = BTreeMap::new();
    while let Some(chunk) = stream.next().await {
        for data in sse.push(&chunk.context("model stream interrupted")?) {
            if data == "[DONE]" {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            if let Some(err) = v.get("error") {
                bail!("model error: {err}");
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
                    let entry = calls.entry(index).or_insert_with(|| ToolCall {
                        id: String::new(),
                        name: String::new(),
                        args: String::new(),
                    });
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
            Msg::User(t) => out.push(json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]})),
            Msg::Assistant { text, calls, replay } => {
                out.extend(replay.iter().cloned());
                if !text.is_empty() {
                    out.push(json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": text}]}));
                }
                for c in calls {
                    out.push(json!({"type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.args}));
                }
            }
            Msg::Tool { id, content, images } => {
                out.push(json!({"type": "function_call_output", "call_id": id, "output": content}));
                let parts: Vec<Value> = images
                    .iter()
                    .filter(|i| !i.data.is_empty())
                    .map(|i| json!({"type": "input_image", "image_url": i.data_url()}))
                    .collect();
                if !parts.is_empty() {
                    let mut content = vec![json!({"type": "input_text", "text": "Screenshot from the step above."})];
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
        body["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.schema, "strict": false}))
            .collect();
    }
    let mut builder = client()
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
    } else if let Some(key) = api_key(provider)? {
        builder = builder.bearer_auth(key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    while let Some(chunk) = stream.next().await {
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
                        }),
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
                    let err = if v["response"]["error"].is_object() {
                        &v["response"]["error"]
                    } else {
                        &v["error"]
                    };
                    bail!(
                        "model error: {}",
                        err["message"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| err.to_string())
                    );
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
            Msg::User(t) => push("user", json!({"type": "text", "text": t})),
            Msg::Assistant { text, calls, .. } => {
                if !text.is_empty() {
                    push("assistant", json!({"type": "text", "text": text}));
                }
                for c in calls {
                    let input: Value = serde_json::from_str(&c.args).unwrap_or(json!({}));
                    push(
                        "assistant",
                        json!({"type": "tool_use", "id": c.id, "name": c.name, "input": input}),
                    );
                }
            }
            Msg::Tool {
                id,
                content,
                images,
            } => {
                let mut blocks = vec![json!({"type": "text", "text": content})];
                blocks.extend(images.iter().filter(|i| !i.data.is_empty()).map(|i| {
                    json!({"type": "image", "source": {"type": "base64", "media_type": i.mime, "data": i.data}})
                }));
                push(
                    "user",
                    json!({"type": "tool_result", "tool_use_id": id, "content": blocks}),
                )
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
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(
                |t| json!({"name": t.name, "description": t.description, "input_schema": t.schema}),
            )
            .collect();
    }
    let mut builder = client()
        .post(format!("{}/v1/messages", base.trim_end_matches('/')))
        .header("anthropic-version", "2023-06-01")
        .json(&body);
    if let Some(key) = api_key(provider)? {
        builder = builder.header("x-api-key", key);
    }
    let resp = send(builder).await?;
    let mut stream = resp.bytes_stream();
    let mut sse = Sse { buf: Vec::new() };
    let mut out = Response::default();
    let mut blocks: BTreeMap<u64, ToolCall> = BTreeMap::new();
    while let Some(chunk) = stream.next().await {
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
                        blocks.insert(
                            v["index"].as_u64().unwrap_or(0),
                            ToolCall {
                                id: b["id"].as_str().unwrap_or_default().into(),
                                name: b["name"].as_str().unwrap_or_default().into(),
                                args: String::new(),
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
                "error" => bail!("model error: {}", v["error"]),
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
fn mock(
    provider: &ProviderConfig,
    req: Request<'_>,
    on_text: &mut (dyn FnMut(&str) + Send),
) -> Result<Response> {
    let path = provider
        .base_url
        .as_deref()
        .context("mock provider needs base_url = path to a JSON script")?;
    let steps: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    let n = req
        .messages
        .iter()
        .filter(|m| matches!(m, Msg::Assistant { .. }))
        .count();
    let step = steps.get(n).cloned().unwrap_or(json!({"text": "Done."}));
    let mut out = Response {
        stop: "end_turn".into(),
        ..Default::default()
    };
    if let Some(t) = step["text"].as_str() {
        out.text = t.into();
        on_text(t);
    }
    if let Some(code) = step["code"].as_str() {
        out.calls.push(ToolCall {
            id: format!("mock_{n}"),
            name: "run".into(),
            args: json!({"code": code}).to_string(),
        });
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
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            Msg::User("hi".into()),
            Msg::Assistant {
                text: "".into(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "run".into(),
                        args: "{}".into(),
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "run".into(),
                        args: "{}".into(),
                    },
                ],
                replay: vec![],
            },
            Msg::Tool {
                id: "a".into(),
                content: "1".into(),
                images: vec![],
            },
            Msg::Tool {
                id: "b".into(),
                content: "2".into(),
                images: vec![],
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
        };
        let out = anthropic_messages(&req);
        assert_eq!(out.len(), 3);
        assert_eq!(out[2]["content"].as_array().unwrap().len(), 2);
        assert!(out[2]["content"][1]["cache_control"].is_object());
    }

    #[test]
    fn responses_input_replays_reasoning_and_pairs_calls() {
        let msgs = vec![
            Msg::User("hi".into()),
            Msg::Assistant {
                text: "Checking.".into(),
                calls: vec![ToolCall {
                    id: "c1".into(),
                    name: "run".into(),
                    args: "{\"code\":\"1\"}".into(),
                }],
                replay: vec![
                    json!({"type": "reasoning", "encrypted_content": "xyz", "summary": []}),
                ],
            },
            Msg::Tool {
                id: "c1".into(),
                content: "1".into(),
                images: vec![],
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
    fn screenshots_reach_every_adapter_without_breaking_tool_pairing() {
        let img = Image {
            handle: "h:1".into(),
            mime: "image/jpeg".into(),
            data: "QUJD".into(),
        };
        let msgs = vec![
            Msg::User("look".into()),
            Msg::Assistant {
                text: String::new(),
                calls: vec![
                    ToolCall {
                        id: "a".into(),
                        name: "run".into(),
                        args: "{}".into(),
                    },
                    ToolCall {
                        id: "b".into(),
                        name: "run".into(),
                        args: "{}".into(),
                    },
                ],
                replay: vec![],
            },
            Msg::Tool {
                id: "a".into(),
                content: "shot".into(),
                images: vec![img],
            },
            Msg::Tool {
                id: "b".into(),
                content: "2".into(),
                images: vec![],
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
