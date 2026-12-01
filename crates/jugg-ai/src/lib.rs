//! Intelligence layer. Providers are interchangeable; tools are not.
//!
//! Two provider shapes, one tool surface:
//! * **Agentic CLIs** (Claude Code, Codex) run their own loop. We launch them
//!   headless with *only* our MCP server (`juggernaught mcp`) attached and
//!   their built-in shell/file tools disabled, and translate their JSON event
//!   streams into [`AgentEvent`]s.
//! * **Chat APIs** (OpenRouter, Anthropic, OpenAI) are driven by our own
//!   [`agent_loop`] against the same [`jugg_tools::Registry`].
//!
//! Either way the approval policy lives in `Registry::call`, so a provider can
//! never publish or delete without the owner clicking Approve.

pub mod agent_loop;
pub mod cli;
pub mod openrouter;
pub mod prompt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    ClaudeCodeCli,
    CodexCli,
    OpenRouter,
    AnthropicApi,
    OpenAiApi,
    /// No provider configured yet: guides the owner through setup.
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
}

/// Streamed to the admin UI over SSE.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    TextDelta { text: String },
    ToolStarted { name: String, args: serde_json::Value },
    ToolFinished { name: String, summary: String, is_error: bool },
    ApprovalRequired { tool: String, summary: String },
    Usage { input_tokens: u64, output_tokens: u64, model: String },
    /// New assets registered from this turn's work (asset cards for the UI).
    Assets { items: serde_json::Value },
    /// Actions waiting for the owner's Approve / Decline.
    Approvals { items: serde_json::Value },
    /// Images waiting for the owner to make in their ChatGPT.
    Handoffs { items: serde_json::Value },
    Done,
    Error { message: String },
}

pub struct InputImage {
    pub name: String,
    pub png: Vec<u8>,
    pub previous_turn: bool,
}

pub struct AgentRequest {
    pub system: String,
    pub history: Vec<ChatMessage>,
    pub user: String,
    pub images: Vec<InputImage>,
    /// Command that starts our MCP server (for CLI providers).
    pub mcp_command: (String, Vec<String>),
    /// Environment for that command (the per-turn bridge token).
    pub mcp_env: Vec<(String, String)>,
    /// Linux production: run the CLI inside bubblewrap (see `cli::CliSandbox`).
    pub sandbox: Option<cli::CliSandbox>,
    pub registry: jugg_tools::Registry,
    pub ctx: jugg_tools::ToolContext,
}

#[derive(Debug, thiserror::Error)]
pub enum AiError {
    #[error("provider not available: {0}")]
    Unavailable(String),
    #[error("provider error: {0}")]
    Provider(String),
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn label(&self) -> String;
    /// Cheap readiness check shown in Settings → Intelligence.
    async fn health(&self) -> Result<String, AiError>;
    async fn run(&self, req: AgentRequest, tx: mpsc::Sender<AgentEvent>) -> Result<(), AiError>;
    /// One question, one plain-text answer: no tools, no history, no streaming.
    /// Used for short structured jobs (writing interview questions, a brand brief).
    /// `cwd` is a private scratch directory for CLI providers.
    async fn complete(&self, _req: Completion<'_>) -> Result<String, AiError> {
        Err(AiError::Unavailable("this provider can't answer one-off questions".into()))
    }
}

/// A tool-free, one-shot request (see [`Provider::complete`]).
pub struct Completion<'a> {
    pub system: &'a str,
    pub prompt: &'a str,
    pub cwd: &'a std::path::Path,
    pub sandbox: Option<&'a cli::CliSandbox>,
    /// Let the model search the web (read-only search, no fetching, no other tools).
    /// Only for research questions; providers without search answer from what they know.
    pub web: bool,
    /// Pictures the model should look at (PNG, JPEG or WebP files), in order:
    /// the prompt refers to them as image 1, image 2, ….
    pub images: &'a [std::path::PathBuf],
}

/// Each picture of a request copied into the CLI's private working folder as
/// `look-<n>.<ext>`, so a model allowed to read only that folder can see them.
/// Returns the relative names, in order.
pub fn stage_images(cwd: &std::path::Path, images: &[std::path::PathBuf]) -> Result<Vec<String>, AiError> {
    let mut names = Vec::new();
    for (i, p) in images.iter().enumerate() {
        let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).filter(|e| ["png", "jpg", "jpeg", "webp", "gif"].contains(&e.as_str())).unwrap_or_else(|| "png".into());
        let name = format!("look-{}.{ext}", i + 1);
        std::fs::copy(p, cwd.join(&name)).map_err(|e| AiError::Provider(format!("couldn't prepare an image: {e}")))?;
        names.push(name);
    }
    Ok(names)
}

/// "data:image/png;base64,…" for a picture file.
pub fn data_url(path: &std::path::Path) -> Result<String, AiError> {
    use base64::Engine;
    let bytes = std::fs::read(path).map_err(|e| AiError::Provider(format!("couldn't read an image: {e}")))?;
    let mime = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/png",
    };
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Used until the owner connects a provider in the setup wizard.
pub struct Offline;

#[async_trait]
impl Provider for Offline {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Offline
    }
    fn label(&self) -> String {
        "Not connected".into()
    }
    async fn health(&self) -> Result<String, AiError> {
        Err(AiError::Unavailable("no provider connected".into()))
    }
    async fn run(&self, _req: AgentRequest, tx: mpsc::Sender<AgentEvent>) -> Result<(), AiError> {
        let text = "I'm not connected to an intelligence provider yet. Open Settings → Intelligence and connect \
                    Claude Code, Codex, or an OpenRouter key, and I'll get to work.";
        for chunk in text.split_inclusive(' ') {
            let _ = tx.send(AgentEvent::TextDelta { text: chunk.into() }).await;
            tokio::time::sleep(std::time::Duration::from_millis(18)).await;
        }
        let _ = tx.send(AgentEvent::Done).await;
        Ok(())
    }
}
