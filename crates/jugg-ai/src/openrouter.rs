//! OpenRouter (and any OpenAI-compatible endpoint). Driven by our own agent loop.

use crate::agent_loop::{run_chat_loop, ChatBackend, ChatTurn, ToolCall};
use crate::{AgentEvent, AgentRequest, AiError, Completion, Provider, ProviderKind};
use async_trait::async_trait;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{json, Value};
use tokio::sync::mpsc;

pub struct OpenRouter {
    pub api_key: SecretString,
    pub model: String,
    pub base_url: String,
    pub http: reqwest::Client,
}

impl OpenRouter {
    pub fn new(api_key: SecretString, model: impl Into<String>) -> Self {
        Self { api_key, model: model.into(), base_url: "https://openrouter.ai/api/v1".into(), http: reqwest::Client::new() }
    }

    async fn send_completion(&self, body: Value) -> Result<ChatTurn, AiError> {
        let resp: Value = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .bearer_auth(self.api_key.expose_secret())
            .header("X-Title", "Juggernaught OS")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let msg = &resp["choices"][0]["message"];
        let calls = msg["tool_calls"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| ToolCall {
                id: c["id"].as_str().unwrap_or_default().into(),
                name: c["function"]["name"].as_str().unwrap_or_default().into(),
                args: serde_json::from_str(c["function"]["arguments"].as_str().unwrap_or("{}")).unwrap_or(json!({})),
            })
            .collect();
        Ok(ChatTurn {
            text: msg["content"].as_str().unwrap_or_default().into(),
            tool_calls: calls,
            raw_assistant: msg.clone(),
            input_tokens: resp["usage"]["prompt_tokens"].as_u64().unwrap_or(0),
            output_tokens: resp["usage"]["completion_tokens"].as_u64().unwrap_or(0),
        })
    }
}

fn request_body(model: &str, messages: &[Value], tools: &[Value], web: bool) -> Value {
    let mut body = json!({ "model": model, "messages": messages });
    // Some upstreams reject an empty tool list: leave it out entirely.
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    if web {
        // The plugin supports models without tool calling.
        body["plugins"] = json!([{ "id": "web" }]);
    }
    body
}

#[async_trait]
impl ChatBackend for OpenRouter {
    async fn complete(&self, messages: &[Value], tools: &[Value]) -> Result<ChatTurn, AiError> {
        self.send_completion(request_body(&self.model, messages, tools, false)).await
    }

    fn model(&self) -> &str {
        &self.model
    }
}

#[async_trait]
impl Provider for OpenRouter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenRouter
    }
    fn label(&self) -> String {
        format!("OpenRouter · {}", self.model)
    }
    async fn health(&self) -> Result<String, AiError> {
        let r = self.http.get(format!("{}/key", self.base_url)).bearer_auth(self.api_key.expose_secret()).send().await?;
        if r.status().is_success() {
            Ok("key valid".into())
        } else {
            Err(AiError::Unavailable(format!("OpenRouter returned {}", r.status())))
        }
    }
    async fn complete(&self, req: Completion<'_>) -> Result<String, AiError> {
        let user = if req.images.is_empty() {
            json!(req.prompt)
        } else {
            let mut parts = vec![json!({ "type": "text", "text": req.prompt })];
            for p in req.images {
                parts.push(json!({ "type": "image_url", "image_url": { "url": crate::data_url(p)? } }));
            }
            json!(parts)
        };
        let messages = [json!({"role": "system", "content": req.system}), json!({"role": "user", "content": user})];
        let body = request_body(&self.model, &messages, &[], req.web);
        Ok(self.send_completion(body).await?.text)
    }
    async fn run(&self, req: AgentRequest, tx: mpsc::Sender<AgentEvent>) -> Result<(), AiError> {
        run_chat_loop(self, req, tx).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_search_plugin_is_opt_in_for_tool_free_requests() {
        let model = "openrouter/auto";
        let messages = [
            json!({ "role": "system", "content": "Research competitors" }),
            json!({ "role": "user", "content": "Find local competitors" }),
        ];

        assert_eq!(
            request_body(model, &messages, &[], false),
            json!({ "model": model, "messages": messages }),
        );
        assert_eq!(
            request_body(model, &messages, &[], true),
            json!({ "model": model, "messages": messages, "plugins": [{ "id": "web" }] }),
        );
    }
}
