use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Deserialize, Serialize, Clone)]
pub struct ChatMessage {
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Serialize)]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

#[derive(Serialize)]
pub struct AiToolResponse {
    pub content: String,
    pub tool_calls: Vec<AiToolCall>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    OpenAi,
    Anthropic,
    Gemini,
}

pub fn normalize_provider(input: &str) -> Result<String, String> {
    let provider = input.trim().to_ascii_lowercase();
    if provider.is_empty() {
        return Ok("deepseek".to_string());
    }
    if provider.len() > 32
        || !provider
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("接口提供商无效".to_string());
    }
    Ok(provider)
}

pub fn protocol_for(provider: &str) -> Protocol {
    match provider {
        "anthropic" => Protocol::Anthropic,
        "gemini" => Protocol::Gemini,
        _ => Protocol::OpenAi,
    }
}

pub fn requires_key(provider: &str) -> bool {
    !matches!(provider, "ollama" | "lmstudio" | "custom")
}

pub fn normalize_base_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix("/chat/completions").unwrap_or(url);
    let url = url.strip_suffix("/messages").unwrap_or(url);
    url.trim_end_matches('/').to_string()
}

pub fn request_endpoint(protocol: Protocol, base_url: &str, model: &str) -> String {
    match protocol {
        Protocol::OpenAi => format!("{base_url}/chat/completions"),
        Protocol::Anthropic => format!("{base_url}/messages"),
        Protocol::Gemini => {
            let model = model.trim().trim_start_matches("models/");
            format!("{base_url}/models/{model}:generateContent")
        }
    }
}

pub fn stream_endpoint(protocol: Protocol, base_url: &str, model: &str) -> String {
    match protocol {
        Protocol::Gemini => {
            let model = model.trim().trim_start_matches("models/");
            format!("{base_url}/models/{model}:streamGenerateContent?alt=sse")
        }
        _ => request_endpoint(protocol, base_url, model),
    }
}

pub fn build_stream_body(protocol: Protocol, mut body: Value) -> Value {
    match protocol {
        Protocol::OpenAi | Protocol::Anthropic => {
            body["stream"] = json!(true);
            body
        }
        Protocol::Gemini => body,
    }
}

struct ToolCallData {
    id: String,
    name: String,
    arguments: String,
    thought_signature: Option<String>,
}

fn openai_tool_calls(value: Option<&Value>) -> Vec<ToolCallData> {
    let mut calls = Vec::new();
    let Some(items) = value.and_then(Value::as_array) else {
        return calls;
    };
    for (i, item) in items.iter().enumerate() {
        let name = item["function"]["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let id = item["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("call_{i}"));
        let arguments = match &item["function"]["arguments"] {
            Value::String(s) => s.clone(),
            Value::Null => "{}".to_string(),
            other => other.to_string(),
        };
        let thought_signature = item["thought_signature"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        calls.push(ToolCallData {
            id,
            name,
            arguments,
            thought_signature,
        });
    }
    calls
}

fn parse_json_object(raw: &str) -> Value {
    serde_json::from_str::<Value>(raw)
        .ok()
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn function_tools(tools: Option<&Value>) -> Vec<&Value> {
    tools
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| &item["function"])
                .filter(|f| !f["name"].as_str().unwrap_or("").is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn push_blocks_with(out: &mut Vec<Value>, role: &str, field: &str, blocks: Vec<Value>) {
    if let Some(last) = out.last_mut() {
        if last["role"].as_str() == Some(role) {
            let mut existing = match &mut last[field] {
                Value::Array(items) => std::mem::take(items),
                Value::String(text) => vec![json!({ "type": "text", "text": text.clone() })],
                _ => Vec::new(),
            };
            existing.extend(blocks);
            last[field] = Value::Array(existing);
            return;
        }
    }
    let mut item = json!({ "role": role });
    item[field] = Value::Array(blocks);
    out.push(item);
}

fn push_blocks(out: &mut Vec<Value>, role: &str, blocks: Vec<Value>) {
    push_blocks_with(out, role, "content", blocks);
}

fn push_parts(out: &mut Vec<Value>, role: &str, parts: Vec<Value>) {
    push_blocks_with(out, role, "parts", parts);
}

fn anthropic_messages(messages: &[ChatMessage]) -> (Option<String>, Vec<Value>) {
    let mut system = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        match message.role.as_str() {
            "system" => {
                if let Some(content) = message.content.as_deref().filter(|s| !s.is_empty()) {
                    system.push(content.to_string());
                }
            }
            "tool" => {
                push_blocks(
                    &mut out,
                    "user",
                    vec![json!({
                        "type": "tool_result",
                        "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                        "content": message.content.clone().unwrap_or_default()
                    })],
                );
            }
            "assistant" => {
                let mut blocks = Vec::new();
                if let Some(content) = message.content.as_deref().filter(|s| !s.is_empty()) {
                    blocks.push(json!({ "type": "text", "text": content }));
                }
                for call in openai_tool_calls(message.tool_calls.as_ref()) {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": parse_json_object(&call.arguments)
                    }));
                }
                if !blocks.is_empty() {
                    push_blocks(&mut out, "assistant", blocks);
                }
            }
            _ => {
                if let Some(content) = message.content.as_deref().filter(|s| !s.is_empty()) {
                    push_blocks(&mut out, "user", vec![json!({ "type": "text", "text": content })]);
                }
            }
        }
    }
    let system = if system.is_empty() {
        None
    } else {
        Some(system.join("\n\n"))
    };
    (system, out)
}

fn build_anthropic_body(model: &str, messages: &[ChatMessage], tools: Option<&Value>) -> Value {
    let (system, msgs) = anthropic_messages(messages);
    let mut body = json!({
        "model": model,
        "max_tokens": 8192,
        "messages": msgs
    });
    if let Some(system) = system {
        body["system"] = json!(system);
    }
    let defs: Vec<Value> = function_tools(tools)
        .into_iter()
        .map(|f| {
            let mut def = json!({
                "name": f["name"],
                "input_schema": f["parameters"].as_object().cloned().map(Value::Object)
                    .unwrap_or_else(|| json!({ "type": "object", "properties": {} }))
            });
            if let Some(description) = f["description"].as_str().filter(|s| !s.is_empty()) {
                def["description"] = json!(description);
            }
            def
        })
        .collect();
    if !defs.is_empty() {
        body["tools"] = json!(defs);
        body["tool_choice"] = json!({ "type": "auto" });
    }
    body
}

fn gemini_schema(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(key, _)| key.as_str() != "additionalProperties" && key.as_str() != "$schema")
                .map(|(key, val)| (key.clone(), gemini_schema(val)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(gemini_schema).collect()),
        other => other.clone(),
    }
}

fn build_gemini_contents(messages: &[ChatMessage]) -> Vec<Value> {
    let mut tool_names: HashMap<String, String> = HashMap::new();
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        match message.role.as_str() {
            "system" => {}
            "tool" => {
                let name = message
                    .tool_call_id
                    .as_ref()
                    .and_then(|id| tool_names.get(id))
                    .cloned()
                    .or_else(|| message.name.clone())
                    .unwrap_or_else(|| "tool".to_string());
                push_parts(
                    &mut out,
                    "user",
                    vec![json!({
                        "functionResponse": {
                            "name": name,
                            "response": { "result": message.content.clone().unwrap_or_default() }
                        }
                    })],
                );
            }
            "assistant" => {
                let mut parts = Vec::new();
                if let Some(content) = message.content.as_deref().filter(|s| !s.is_empty()) {
                    parts.push(json!({ "text": content }));
                }
                for call in openai_tool_calls(message.tool_calls.as_ref()) {
                    tool_names.insert(call.id, call.name.clone());
                    let mut part = json!({
                        "functionCall": {
                            "name": call.name,
                            "args": parse_json_object(&call.arguments)
                        }
                    });
                    if let Some(signature) = call.thought_signature {
                        part["thoughtSignature"] = json!(signature);
                    }
                    parts.push(part);
                }
                if !parts.is_empty() {
                    push_parts(&mut out, "model", parts);
                }
            }
            _ => {
                if let Some(content) = message.content.as_deref().filter(|s| !s.is_empty()) {
                    push_parts(&mut out, "user", vec![json!({ "text": content })]);
                }
            }
        }
    }
    out
}

fn build_gemini_body(_model: &str, messages: &[ChatMessage], tools: Option<&Value>) -> Value {
    let system = messages
        .iter()
        .filter(|m| m.role == "system")
        .filter_map(|m| m.content.as_deref().filter(|s| !s.is_empty()))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut body = json!({
        "contents": build_gemini_contents(messages)
    });
    if !system.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    let declarations: Vec<Value> = function_tools(tools)
        .into_iter()
        .map(|f| {
            let params = f["parameters"]
                .as_object()
                .cloned()
                .map(Value::Object)
                .unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            let mut decl = json!({
                "name": f["name"],
                "parameters": gemini_schema(&params)
            });
            if let Some(description) = f["description"].as_str().filter(|s| !s.is_empty()) {
                decl["description"] = json!(description);
            }
            decl
        })
        .collect();
    if !declarations.is_empty() {
        body["tools"] = json!([{ "functionDeclarations": declarations }]);
        body["toolConfig"] = json!({ "functionCallingConfig": { "mode": "AUTO" } });
    }
    body
}

pub fn build_request_body(
    protocol: Protocol,
    model: &str,
    messages: &[ChatMessage],
    tools: Option<&Value>,
) -> Value {
    match protocol {
        Protocol::OpenAi => {
            let mut body = json!({
                "model": model,
                "messages": messages
            });
            if let Some(tools) = tools {
                if tools.as_array().map(|a| !a.is_empty()).unwrap_or(false) {
                    body["tools"] = tools.clone();
                    body["tool_choice"] = json!("auto");
                }
            }
            body
        }
        Protocol::Anthropic => build_anthropic_body(model, messages, tools),
        Protocol::Gemini => build_gemini_body(model, messages, tools),
    }
}

pub fn parse_openai_response(value: &Value) -> Result<AiToolResponse, String> {
    let message = &value["choices"][0]["message"];
    if !message.is_object() {
        return Err("AI 返回格式异常".to_string());
    }
    let content = message["content"].as_str().unwrap_or("").to_string();
    let mut tool_calls = Vec::new();
    if let Some(items) = message["tool_calls"].as_array() {
        for (i, item) in items.iter().enumerate() {
            let name = item["function"]["name"].as_str().unwrap_or("").to_string();
            if name.is_empty() {
                continue;
            }
            let id = item["id"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("call_{i}"));
            let raw_args = &item["function"]["arguments"];
            let arguments = if let Some(s) = raw_args.as_str() {
                s.to_string()
            } else if raw_args.is_object() {
                raw_args.to_string()
            } else {
                "{}".to_string()
            };
            tool_calls.push(AiToolCall {
                id,
                name,
                arguments,
                thought_signature: None,
            });
        }
    }
    Ok(AiToolResponse {
        content,
        tool_calls,
    })
}

fn parse_anthropic_response(value: &Value) -> Result<AiToolResponse, String> {
    let blocks = value["content"]
        .as_array()
        .ok_or_else(|| "AI 返回格式异常".to_string())?;
    let mut content = String::new();
    let mut tool_calls = Vec::new();
    for (i, block) in blocks.iter().enumerate() {
        match block["type"].as_str() {
            Some("text") => {
                if let Some(text) = block["text"].as_str() {
                    content.push_str(text);
                }
            }
            Some("tool_use") => {
                let name = block["name"].as_str().unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let id = block["id"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call_{i}"));
                let arguments = block["input"]
                    .as_object()
                    .map(|_| block["input"].to_string())
                    .unwrap_or_else(|| "{}".to_string());
                tool_calls.push(AiToolCall {
                    id,
                    name,
                    arguments,
                    thought_signature: None,
                });
            }
            _ => {}
        }
    }
    Ok(AiToolResponse {
        content,
        tool_calls,
    })
}

fn parse_gemini_response(value: &Value) -> Result<AiToolResponse, String> {
    let parts = value["candidates"][0]["content"]["parts"]
        .as_array()
        .ok_or_else(|| "AI 返回格式异常".to_string())?;
    let mut content = String::new();
    let mut tool_calls = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if part["thought"].as_bool() == Some(true) {
            continue;
        }
        if let Some(text) = part["text"].as_str() {
            content.push_str(text);
        }
        let call = &part["functionCall"];
        let name = call["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let id = call["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("call_{i}"));
        let arguments = call["args"]
            .as_object()
            .map(|_| call["args"].to_string())
            .unwrap_or_else(|| "{}".to_string());
        let thought_signature = part["thoughtSignature"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        tool_calls.push(AiToolCall {
            id,
            name,
            arguments,
            thought_signature,
        });
    }
    Ok(AiToolResponse {
        content,
        tool_calls,
    })
}

pub fn parse_response(protocol: Protocol, value: &Value) -> Result<AiToolResponse, String> {
    match protocol {
        Protocol::OpenAi => parse_openai_response(value),
        Protocol::Anthropic => parse_anthropic_response(value),
        Protocol::Gemini => parse_gemini_response(value),
    }
}

pub struct AnthropicPartialBlock {
    kind: String,
    id: String,
    name: String,
    arguments: String,
    initial_input: Option<Value>,
}

pub struct StreamDelta {
    pub content: Option<String>,
    pub reasoning: Option<String>,
}

pub enum StreamState {
    OpenAi {
        content: String,
        reasoning: String,
        calls: std::collections::BTreeMap<u64, (String, String, String)>,
    },
    Anthropic {
        content: String,
        reasoning: String,
        blocks: std::collections::BTreeMap<u64, AnthropicPartialBlock>,
    },
    Gemini {
        content: String,
        reasoning: String,
        calls: Vec<AiToolCall>,
    },
}

impl StreamState {
    pub fn new(protocol: Protocol) -> Self {
        match protocol {
            Protocol::OpenAi => Self::OpenAi {
                content: String::new(),
                reasoning: String::new(),
                calls: std::collections::BTreeMap::new(),
            },
            Protocol::Anthropic => Self::Anthropic {
                content: String::new(),
                reasoning: String::new(),
                blocks: std::collections::BTreeMap::new(),
            },
            Protocol::Gemini => Self::Gemini {
                content: String::new(),
                reasoning: String::new(),
                calls: Vec::new(),
            },
        }
    }

    pub fn feed(&mut self, value: &Value) -> Result<StreamDelta, String> {
        if let Some(error) = value.get("error").filter(|v| !v.is_null()) {
            let message = error["message"]
                .as_str()
                .or_else(|| error.as_str())
                .unwrap_or("AI 流式响应错误");
            return Err(message.to_string());
        }
        let mut delta = String::new();
        let mut reasoning_delta = String::new();
        match self {
            Self::OpenAi {
                content,
                reasoning,
                calls,
            } => {
                let data = &value["choices"][0]["delta"];
                if let Some(text) = data["content"].as_str() {
                    content.push_str(text);
                    delta.push_str(text);
                }
                let thought = data["reasoning_content"]
                    .as_str()
                    .or_else(|| data["reasoning"].as_str())
                    .or_else(|| data["thinking"].as_str());
                if let Some(text) = thought {
                    reasoning.push_str(text);
                    reasoning_delta.push_str(text);
                }
                if let Some(items) = data["tool_calls"].as_array() {
                    for item in items {
                        let index = item["index"].as_u64().unwrap_or(0);
                        let (id, name, arguments) = calls.entry(index).or_default();
                        if let Some(next_id) = item["id"].as_str().filter(|s| !s.is_empty()) {
                            *id = next_id.to_string();
                        }
                        if let Some(next_name) = item["function"]["name"].as_str() {
                            if name.is_empty() {
                                *name = next_name.to_string();
                            } else if next_name == name {
                                // 部分兼容接口会在每个分片重复完整名称。
                            } else if next_name.starts_with(name.as_str()) {
                                *name = next_name.to_string();
                            } else {
                                name.push_str(next_name);
                            }
                        }
                        if let Some(next_args) = item["function"]["arguments"].as_str() {
                            arguments.push_str(next_args);
                        }
                    }
                }
            }
            Self::Anthropic {
                content,
                reasoning,
                blocks,
            } => {
                match value["type"].as_str() {
                    Some("content_block_start") => {
                        let index = value["index"].as_u64().unwrap_or(0);
                        let block = &value["content_block"];
                        let kind = block["type"].as_str().unwrap_or("").to_string();
                        if kind == "text" {
                            if let Some(text) = block["text"].as_str().filter(|s| !s.is_empty()) {
                                content.push_str(text);
                                delta.push_str(text);
                            }
                        } else if kind == "thinking" {
                            if let Some(text) = block["thinking"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                            {
                                reasoning.push_str(text);
                                reasoning_delta.push_str(text);
                            }
                        }
                        let initial_input = block
                            .get("input")
                            .filter(|input| {
                                input.as_object().map(|o| !o.is_empty()).unwrap_or(false)
                            })
                            .cloned();
                        blocks.insert(
                            index,
                            AnthropicPartialBlock {
                                kind,
                                id: block["id"].as_str().unwrap_or("").to_string(),
                                name: block["name"].as_str().unwrap_or("").to_string(),
                                arguments: String::new(),
                                initial_input,
                            },
                        );
                    }
                    Some("content_block_delta") => {
                        let index = value["index"].as_u64().unwrap_or(0);
                        let event = &value["delta"];
                        match event["type"].as_str() {
                            Some("text_delta") => {
                                if let Some(text) = event["text"].as_str() {
                                    content.push_str(text);
                                    delta.push_str(text);
                                }
                            }
                            Some("thinking_delta") => {
                                if let Some(text) = event["thinking"].as_str() {
                                    reasoning.push_str(text);
                                    reasoning_delta.push_str(text);
                                }
                            }
                            Some("input_json_delta") => {
                                if let Some(part) = event["partial_json"].as_str() {
                                    let block = blocks.entry(index).or_insert_with(|| {
                                        AnthropicPartialBlock {
                                            kind: "tool_use".to_string(),
                                            id: String::new(),
                                            name: String::new(),
                                            arguments: String::new(),
                                            initial_input: None,
                                        }
                                    });
                                    block.arguments.push_str(part);
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            Self::Gemini {
                content,
                reasoning,
                calls,
            } => {
                if let Some(parts) = value["candidates"][0]["content"]["parts"].as_array() {
                    for part in parts {
                        if part["thought"].as_bool() == Some(true) {
                            if let Some(text) = part["text"].as_str() {
                                reasoning.push_str(text);
                                reasoning_delta.push_str(text);
                            }
                            continue;
                        }
                        if let Some(text) = part["text"].as_str() {
                            content.push_str(text);
                            delta.push_str(text);
                        }
                        let call = &part["functionCall"];
                        let name = call["name"].as_str().unwrap_or("").to_string();
                        if name.is_empty() {
                            continue;
                        }
                        let id = call["id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("call_{}", calls.len()));
                        let arguments = call["args"]
                            .as_object()
                            .map(|_| call["args"].to_string())
                            .unwrap_or_else(|| "{}".to_string());
                        let thought_signature = part["thoughtSignature"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        calls.push(AiToolCall {
                            id,
                            name,
                            arguments,
                            thought_signature,
                        });
                    }
                }
            }
        }
        Ok(StreamDelta {
            content: (!delta.is_empty()).then_some(delta),
            reasoning: (!reasoning_delta.is_empty()).then_some(reasoning_delta),
        })
    }

    pub fn finish(self) -> AiToolResponse {
        match self {
            Self::OpenAi { content, calls, .. } => {
                let tool_calls = calls
                    .into_values()
                    .filter(|(_, name, _)| !name.is_empty())
                    .enumerate()
                    .map(|(i, (id, name, arguments))| AiToolCall {
                        id: if id.is_empty() {
                            format!("call_{i}")
                        } else {
                            id
                        },
                        name,
                        arguments: if arguments.is_empty() {
                            "{}".to_string()
                        } else {
                            arguments
                        },
                        thought_signature: None,
                    })
                    .collect();
                AiToolResponse {
                    content,
                    tool_calls,
                }
            }
            Self::Anthropic {
                content, blocks, ..
            } => {
                let mut tool_calls = Vec::new();
                for block in blocks.into_values() {
                    if block.kind != "tool_use" || block.name.is_empty() {
                        continue;
                    }
                    let arguments = if !block.arguments.is_empty() {
                        block.arguments
                    } else if let Some(input) = block.initial_input {
                        input.to_string()
                    } else {
                        "{}".to_string()
                    };
                    let id = if block.id.is_empty() {
                        format!("call_{}", tool_calls.len())
                    } else {
                        block.id
                    };
                    tool_calls.push(AiToolCall {
                        id,
                        name: block.name,
                        arguments,
                        thought_signature: None,
                    });
                }
                AiToolResponse {
                    content,
                    tool_calls,
                }
            }
            Self::Gemini { content, calls, .. } => AiToolResponse { content, tool_calls: calls },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> ChatMessage {
        ChatMessage {
            role: role.to_string(),
            content: Some(content.to_string()),
            tool_calls: None,
            tool_call_id: None,
            name: None,
        }
    }

    fn test_tools() -> Value {
        json!([{
            "type": "function",
            "function": {
                "name": "search_notes",
                "description": "搜索笔记",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"],
                    "additionalProperties": false
                }
            }
        }])
    }

    #[test]
    fn provider_protocol_and_key_rules() {
        assert_eq!(normalize_provider("  ").unwrap(), "deepseek");
        assert_eq!(normalize_provider(" Anthropic ").unwrap(), "anthropic");
        assert!(normalize_provider("bad provider").is_err());
        assert_eq!(protocol_for("anthropic"), Protocol::Anthropic);
        assert_eq!(protocol_for("gemini"), Protocol::Gemini);
        assert_eq!(protocol_for("openai"), Protocol::OpenAi);
        assert!(!requires_key("ollama"));
        assert!(!requires_key("lmstudio"));
        assert!(!requires_key("custom"));
        assert!(requires_key("deepseek"));
        assert!(requires_key("anthropic"));
    }

    #[test]
    fn endpoints_and_normalization() {
        assert_eq!(
            normalize_base_url("https://api.deepseek.com/v1/chat/completions/"),
            "https://api.deepseek.com/v1"
        );
        assert_eq!(
            normalize_base_url("https://api.anthropic.com/v1/messages"),
            "https://api.anthropic.com/v1"
        );
        assert_eq!(
            request_endpoint(Protocol::OpenAi, "https://x/v1", "m"),
            "https://x/v1/chat/completions"
        );
        assert_eq!(
            request_endpoint(Protocol::Anthropic, "https://api.anthropic.com/v1", "claude"),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            request_endpoint(Protocol::Gemini, "https://g/v1beta", "models/gemini-2.5-flash"),
            "https://g/v1beta/models/gemini-2.5-flash:generateContent"
        );
    }

    #[test]
    fn openai_body_and_response_roundtrip() {
        let body = build_request_body(
            Protocol::OpenAi,
            "deepseek-chat",
            &[msg("system", "sys"), msg("user", "hi")],
            Some(&test_tools()),
        );
        assert_eq!(body["model"], "deepseek-chat");
        assert_eq!(body["messages"][1]["content"], "hi");
        assert_eq!(body["tool_choice"], "auto");
        let empty_tools = Some(json!([]));
        let no_tools = build_request_body(
            Protocol::OpenAi,
            "m",
            &[msg("user", "hi")],
            empty_tools.as_ref(),
        );
        assert!(no_tools.get("tools").is_none());

        let response = json!({
            "choices": [{
                "message": {
                    "content": "hi",
                    "tool_calls": [
                        {"id": "c1", "function": {"name": "list_notes", "arguments": "{}"}},
                        {"function": {"name": "", "arguments": "{}"}},
                        {"function": {"name": "read_note"}}
                    ]
                }
            }]
        });
        let parsed = parse_openai_response(&response).unwrap();
        assert_eq!(parsed.content, "hi");
        assert_eq!(parsed.tool_calls.len(), 2);
        assert_eq!(parsed.tool_calls[0].id, "c1");
        assert_eq!(parsed.tool_calls[0].name, "list_notes");
        assert_eq!(parsed.tool_calls[0].arguments, "{}");
        assert_eq!(parsed.tool_calls[1].id, "call_2");
        assert_eq!(parsed.tool_calls[1].arguments, "{}");
        assert!(parse_openai_response(&json!({"choices": []})).is_err());
    }

    #[test]
    fn anthropic_body_maps_system_tools_and_tool_history() {
        let messages = vec![
            msg("system", "sys"),
            msg("user", "hi"),
            ChatMessage {
                role: "assistant".to_string(),
                content: Some("查一下".to_string()),
                tool_calls: Some(json!([{
                    "id": "call_1",
                    "type": "function",
                    "function": { "name": "search_notes", "arguments": "{\"query\":\"Rust\"}" }
                }])),
                tool_call_id: None,
                name: None,
            },
            ChatMessage {
                role: "tool".to_string(),
                content: Some("结果A".to_string()),
                tool_calls: None,
                tool_call_id: Some("call_1".to_string()),
                name: None,
            },
            ChatMessage {
                role: "tool".to_string(),
                content: Some("结果B".to_string()),
                tool_calls: None,
                tool_call_id: Some("call_2".to_string()),
                name: None,
            },
        ];
        let body = build_request_body(Protocol::Anthropic, "claude", &messages, Some(&test_tools()));
        assert_eq!(body["system"], "sys");
        assert_eq!(body["max_tokens"], 8192);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][1]["role"], "assistant");
        assert_eq!(body["messages"][1]["content"][1]["type"], "tool_use");
        assert_eq!(body["messages"][1]["content"][1]["input"]["query"], "Rust");
        let tool_turn = &body["messages"][2];
        assert_eq!(tool_turn["role"], "user");
        assert_eq!(tool_turn["content"].as_array().unwrap().len(), 2);
        assert_eq!(tool_turn["content"][0]["tool_use_id"], "call_1");
        assert_eq!(tool_turn["content"][1]["type"], "tool_result");
        assert_eq!(body["tools"][0]["name"], "search_notes");
        assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
        assert_eq!(body["tool_choice"]["type"], "auto");
    }

    #[test]
    fn anthropic_response_parses_text_and_tool_use() {
        let response = json!({
            "content": [
                { "type": "text", "text": "你好" },
                { "type": "tool_use", "id": "tu1", "name": "read_note", "input": { "note_id": 3 } },
                { "type": "tool_use", "name": "list_notes", "input": {} }
            ]
        });
        let parsed = parse_response(Protocol::Anthropic, &response).unwrap();
        assert_eq!(parsed.content, "你好");
        assert_eq!(parsed.tool_calls.len(), 2);
        assert_eq!(parsed.tool_calls[0].id, "tu1");
        assert_eq!(parsed.tool_calls[0].name, "read_note");
        assert_eq!(parsed.tool_calls[0].arguments, "{\"note_id\":3}");
        assert_eq!(parsed.tool_calls[1].id, "call_2");
        assert_eq!(parsed.tool_calls[1].arguments, "{}");
        assert!(parse_response(Protocol::Anthropic, &json!({})).is_err());
    }

    #[test]
    fn gemini_body_maps_system_tools_calls_and_signatures() {
        let messages = vec![
            msg("system", "sys"),
            msg("user", "hi"),
            ChatMessage {
                role: "assistant".to_string(),
                content: None,
                tool_calls: Some(json!([{
                    "id": "call_1",
                    "thought_signature": "sig-1",
                    "function": { "name": "search_notes", "arguments": "{\"query\":\"Rust\"}" }
                }])),
                tool_call_id: None,
                name: None,
            },
            ChatMessage {
                role: "tool".to_string(),
                content: Some("结果A".to_string()),
                tool_calls: None,
                tool_call_id: Some("call_1".to_string()),
                name: None,
            },
        ];
        let body = build_request_body(Protocol::Gemini, "gemini-2.5-flash", &messages, Some(&test_tools()));
        assert_eq!(body["systemInstruction"]["parts"][0]["text"], "sys");
        assert_eq!(body["contents"][0]["role"], "user");
        assert_eq!(body["contents"][0]["parts"][0]["text"], "hi");
        assert_eq!(body["contents"][1]["role"], "model");
        assert_eq!(body["contents"][1]["parts"][0]["functionCall"]["args"]["query"], "Rust");
        assert_eq!(body["contents"][1]["parts"][0]["thoughtSignature"], "sig-1");
        assert_eq!(body["contents"][2]["role"], "user");
        assert_eq!(body["contents"][2]["parts"][0]["functionResponse"]["name"], "search_notes");
        assert_eq!(body["contents"][2]["parts"][0]["functionResponse"]["response"]["result"], "结果A");
        let params = &body["tools"][0]["functionDeclarations"][0]["parameters"];
        assert!(params.get("additionalProperties").is_none());
        assert_eq!(params["properties"]["query"]["type"], "string");
        assert_eq!(body["toolConfig"]["functionCallingConfig"]["mode"], "AUTO");
    }

    #[test]
    fn stream_endpoints_and_bodies_are_protocol_specific() {
        assert_eq!(
            stream_endpoint(Protocol::OpenAi, "https://x/v1", "m"),
            "https://x/v1/chat/completions"
        );
        assert_eq!(
            stream_endpoint(Protocol::Anthropic, "https://a/v1", "c"),
            "https://a/v1/messages"
        );
        assert_eq!(
            stream_endpoint(Protocol::Gemini, "https://g/v1beta", "gemini-2.5-flash"),
            "https://g/v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse"
        );
        let openai = build_stream_body(
            Protocol::OpenAi,
            build_request_body(Protocol::OpenAi, "m", &[msg("user", "hi")], None),
        );
        assert_eq!(openai["stream"], true);
        let anthropic = build_stream_body(
            Protocol::Anthropic,
            build_request_body(Protocol::Anthropic, "c", &[msg("user", "hi")], None),
        );
        assert_eq!(anthropic["stream"], true);
        let gemini = build_stream_body(
            Protocol::Gemini,
            build_request_body(Protocol::Gemini, "g", &[msg("user", "hi")], None),
        );
        assert!(gemini.get("stream").is_none());
    }

    #[test]
    fn openai_stream_accumulates_text_and_tool_calls() {
        let mut state = StreamState::new(Protocol::OpenAi);
        let chunks = [
            json!({"choices":[{"delta":{"reasoning_content":"先想一下"}}]}),
            json!({"choices":[{"delta":{"content":"你"}}]}),
            json!({"choices":[{"delta":{"tool_calls":[
                {"index":0,"id":"c1","function":{"name":"read_note","arguments":"{\"note"}}
            ]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[
                {"index":0,"function":{"name":"read_note"}}
            ]}}]}),
            json!({"choices":[{"delta":{"tool_calls":[
                {"index":0,"function":{"arguments":"_id\":3}"}}]}}]}),
            json!({"choices":[{"delta":{"content":"好"}}]}),
            json!({"choices":[{"delta":{},"finish_reason":"stop"}]}),
        ];
        let mut deltas = Vec::new();
        let mut reasoning = Vec::new();
        for chunk in chunks {
            let delta = state.feed(&chunk).unwrap();
            if let Some(content) = delta.content {
                deltas.push(content);
            }
            if let Some(thought) = delta.reasoning {
                reasoning.push(thought);
            }
        }
        assert_eq!(deltas, vec!["你", "好"]);
        assert_eq!(reasoning, vec!["先想一下"]);
        let response = state.finish();
        assert_eq!(response.content, "你好");
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].id, "c1");
        assert_eq!(response.tool_calls[0].name, "read_note");
        assert_eq!(response.tool_calls[0].arguments, "{\"note_id\":3}");
        assert!(state_error().is_err());

        let mut split = StreamState::new(Protocol::OpenAi);
        for chunk in ["ap", "p", "end_note"] {
            split
                .feed(&json!({"choices":[{"delta":{"tool_calls":[
                    {"index":0,"id":"c2","function":{"name":chunk,"arguments":"{}"}}
                ]}}]}))
                .unwrap();
        }
        assert_eq!(split.finish().tool_calls[0].name, "append_note");
    }

    fn state_error() -> Result<(), String> {
        let mut state = StreamState::new(Protocol::OpenAi);
        state.feed(&json!({"error":{"message":"bad key"}})).map(|_| ())
    }

    #[test]
    fn anthropic_stream_accumulates_text_and_tool_input() {
        let mut state = StreamState::new(Protocol::Anthropic);
        let events = [
            json!({"type":"message_start"}),
            json!({"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"分析"}}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}),
            json!({"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"你好"}}),
            json!({"type":"content_block_stop","index":1}),
            json!({"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"tu1","name":"read_note","input":{}}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"note_id\":"}}),
            json!({"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"3}"}}),
            json!({"type":"content_block_stop","index":2}),
            json!({"type":"message_stop"}),
        ];
        let mut deltas = Vec::new();
        let mut reasoning = Vec::new();
        for event in events {
            let delta = state.feed(&event).unwrap();
            if let Some(content) = delta.content {
                deltas.push(content);
            }
            if let Some(thought) = delta.reasoning {
                reasoning.push(thought);
            }
        }
        assert_eq!(deltas, vec!["你好"]);
        assert_eq!(reasoning, vec!["分析"]);
        let response = state.finish();
        assert_eq!(response.content, "你好");
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].id, "tu1");
        assert_eq!(response.tool_calls[0].name, "read_note");
        assert_eq!(response.tool_calls[0].arguments, "{\"note_id\":3}");
        assert_eq!(response.tool_calls[0].thought_signature, None);
    }

    #[test]
    fn gemini_stream_accumulates_text_calls_and_signature() {
        let mut state = StreamState::new(Protocol::Gemini);
        let events = [
            json!({"candidates":[{"content":{"parts":[{"text":"思考","thought":true}]}}]}),
            json!({"candidates":[{"content":{"parts":[{"text":"回"}]}}]}),
            json!({"candidates":[{"content":{"parts":[{"text":"答"}]}}]}),
            json!({"candidates":[{"content":{"parts":[{
                "functionCall":{"name":"list_notes","args":{}},
                "thoughtSignature":"sig-1"
            }]}}]}),
        ];
        let mut deltas = Vec::new();
        let mut reasoning = Vec::new();
        for event in events {
            let delta = state.feed(&event).unwrap();
            if let Some(content) = delta.content {
                deltas.push(content);
            }
            if let Some(thought) = delta.reasoning {
                reasoning.push(thought);
            }
        }
        assert_eq!(deltas, vec!["回", "答"]);
        assert_eq!(reasoning, vec!["思考"]);
        let response = state.finish();
        assert_eq!(response.content, "回答");
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].id, "call_0");
        assert_eq!(response.tool_calls[0].name, "list_notes");
        assert_eq!(response.tool_calls[0].arguments, "{}");
        assert_eq!(response.tool_calls[0].thought_signature.as_deref(), Some("sig-1"));
    }

    #[test]
    fn gemini_response_parses_text_thought_and_function_calls() {
        let response = json!({
            "candidates": [{
                "content": {
                    "parts": [
                        { "text": "思考", "thought": true },
                        { "text": "回答" },
                        { "functionCall": { "name": "list_notes", "args": {} }, "thoughtSignature": "sig-9" },
                        { "functionCall": { "name": "read_note", "args": { "note_id": 7 } } }
                    ]
                }
            }]
        });
        let parsed = parse_response(Protocol::Gemini, &response).unwrap();
        assert_eq!(parsed.content, "回答");
        assert_eq!(parsed.tool_calls.len(), 2);
        assert_eq!(parsed.tool_calls[0].id, "call_2");
        assert_eq!(parsed.tool_calls[0].thought_signature.as_deref(), Some("sig-9"));
        assert_eq!(parsed.tool_calls[0].arguments, "{}");
        assert_eq!(parsed.tool_calls[1].name, "read_note");
        assert_eq!(parsed.tool_calls[1].arguments, "{\"note_id\":7}");
        assert!(parse_response(Protocol::Gemini, &json!({ "candidates": [] })).is_err());
    }
}
