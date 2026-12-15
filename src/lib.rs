//! Ailloy: Vendor-flexible AI integration for Rust tools.
//!
//! Ailloy is built for developers shipping tools to other users when those users may
//! have access to different AI vendors or environments. Integrate once in Rust, then
//! let each user configure the AI path they already have.
//!
//! Supported options include OpenAI, Anthropic, Azure OpenAI, Microsoft Foundry,
//! Google Vertex AI, Ollama, TypeSafe (eval), and local CLI agents (Claude, Codex, Copilot).
//!
//! # Quick start
//!
//! ```no_run
//! use ailloy::{Client, Message};
//!
//! # async fn example() -> anyhow::Result<()> {
//! let client = Client::from_config()?;
//! let response = client.chat(&[Message::user("Hello!")]).await?;
//! println!("{}", response.content);
//! # Ok(())
//! # }
//! ```

pub mod anthropic;
pub mod azure;
#[cfg(feature = "config-tui")]
pub mod azure_discover;
pub mod blocking;
pub mod client;
pub mod config;
#[cfg(feature = "config-tui")]
pub mod config_tui;
pub mod conversation;
pub mod discover;
pub mod error;
pub mod eval;
pub mod foundry;
pub mod local_agent;
mod mai_images;
pub mod managed_identity;
pub mod ollama;
pub mod openai;
mod openai_images;
pub mod params;
pub mod pricing;
pub mod retirement;
pub mod terminal;
#[cfg(feature = "config-tui")]
pub(crate) mod tui;
pub mod types;
pub mod typesafe;
pub mod vertex;
mod video_jobs;

// Re-export commonly used types at the crate root.
pub use client::{Client, FailedNode, FailoverHook, FailoverNotice, Provider};
pub use config::{AiNode, Auth, Capability, EmbeddingMetadata};
pub use conversation::{ChatHistory, Conversation, InMemoryHistory};
pub use error::{ClientError, ErrorKind, ProviderError, error_kind};
pub use eval::{
    Answer, BoundingBox, Calibration, EvalImage, EvalOptions, EvalResponse, Question, Questions,
    YesNoCriteria,
};
pub use types::{
    Background, ChatOptions, ChatResponse, ChatStream, ContentPart, EmbedOptions, EmbedResponse,
    ImageFormat, ImageOptions, ImageResponse, InputFidelity, Message, MessageContent, Moderation,
    ResponseFormat, Role, StreamEvent, Task, Usage, VideoJob, VideoJobStatus, VideoOptions,
    VideoProgress, VideoResponse,
};
