//! Blocking (synchronous) client.
//!
//! Provides a sync wrapper around the async client for applications that don't
//! use an async runtime. Uses its own internal tokio runtime, similar to
//! `reqwest::blocking`.
//!
//! **Note:** Cannot be called from within an existing async runtime.
//!
//! # Example
//!
//! ```no_run
//! use ailloy::blocking::Client;
//! use ailloy::Message;
//!
//! let client = Client::from_config().unwrap();
//! let response = client.chat(&[Message::user("Hello!")]).unwrap();
//! println!("{}", response.content);
//! ```

use anyhow::{Context, Result};

use crate::types::{
    ChatOptions, ChatResponse, EmbedOptions, EmbedResponse, ImageOptions, ImageResponse, Message,
    StreamEvent, Task, VideoJob, VideoOptions, VideoResponse,
};

/// A synchronous client wrapping the async [`crate::Client`].
pub struct Client {
    inner: crate::Client,
    runtime: tokio::runtime::Runtime,
}

impl Client {
    /// Create a client from the default config (uses `defaults.chat` node).
    pub fn from_config() -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let inner = crate::Client::from_config()?;
        Ok(Self { inner, runtime })
    }

    /// Create a client using a specific node by ID or alias.
    pub fn with_node(id_or_alias: &str) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let inner = crate::Client::with_node(id_or_alias)?;
        Ok(Self { inner, runtime })
    }

    /// Create a client for a specific capability (uses the capability's default node).
    pub fn for_capability(cap: &str) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let inner = crate::Client::for_capability(cap)?;
        Ok(Self { inner, runtime })
    }

    /// Create a client for a specific task type.
    pub fn for_task(task: Task) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let inner = crate::Client::for_task(task)?;
        Ok(Self { inner, runtime })
    }

    /// Create a client wrapping an existing async client.
    pub fn from_async(inner: crate::Client) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        Ok(Self { inner, runtime })
    }

    /// Send a simple chat request.
    pub fn chat(&self, messages: &[Message]) -> Result<ChatResponse> {
        self.runtime.block_on(self.inner.chat(messages))
    }

    /// Send a chat request with options.
    pub fn chat_with(&self, messages: &[Message], options: &ChatOptions) -> Result<ChatResponse> {
        self.runtime
            .block_on(self.inner.chat_with(messages, options))
    }

    /// Send a streaming chat request.
    ///
    /// Returns an iterator over stream events.
    pub fn chat_stream(&self, messages: &[Message]) -> Result<BlockingChatStream<'_>> {
        let stream = self.runtime.block_on(self.inner.chat_stream(messages))?;
        Ok(BlockingChatStream {
            stream,
            runtime: &self.runtime,
        })
    }

    /// Generate an image from a text prompt.
    pub fn generate_image(&self, prompt: &str) -> Result<ImageResponse> {
        self.runtime.block_on(self.inner.generate_image(prompt))
    }

    /// Generate an image with options.
    #[deprecated(
        since = "2.0.0",
        note = "use generate_images_with; image models can return multiple variants"
    )]
    pub fn generate_image_with(
        &self,
        prompt: &str,
        options: &ImageOptions,
    ) -> Result<ImageResponse> {
        self.runtime
            .block_on(self.inner.generate_images_with(prompt, options))?
            .into_iter()
            .next()
            .context("Provider returned no images")
    }

    /// Generate one or more images from a text prompt.
    pub fn generate_images(&self, prompt: &str) -> Result<Vec<ImageResponse>> {
        self.runtime.block_on(self.inner.generate_images(prompt))
    }

    /// Generate one or more images with options.
    pub fn generate_images_with(
        &self,
        prompt: &str,
        options: &ImageOptions,
    ) -> Result<Vec<ImageResponse>> {
        self.runtime
            .block_on(self.inner.generate_images_with(prompt, options))
    }

    /// Generate embeddings for multiple texts.
    pub fn embed(&self, texts: &[&str]) -> Result<EmbedResponse> {
        self.runtime.block_on(self.inner.embed(texts))
    }

    /// Generate embeddings with options.
    pub fn embed_with(&self, texts: &[&str], options: &EmbedOptions) -> Result<EmbedResponse> {
        self.runtime.block_on(self.inner.embed_with(texts, options))
    }

    /// Embed a single text, returning the vector directly.
    pub fn embed_one(&self, text: &str) -> Result<Vec<f32>> {
        self.runtime.block_on(self.inner.embed_one(text))
    }

    /// Evaluate typed questions about `state` (blocking).
    pub fn eval(
        &self,
        state: impl Into<serde_json::Value>,
        questions: &crate::eval::Questions,
    ) -> Result<crate::eval::EvalResponse> {
        self.runtime.block_on(self.inner.eval(state, questions))
    }

    /// Evaluate with images or long context (blocking).
    pub fn eval_with(
        &self,
        state: impl Into<serde_json::Value>,
        questions: &crate::eval::Questions,
        options: &crate::eval::EvalOptions,
    ) -> Result<crate::eval::EvalResponse> {
        self.runtime
            .block_on(self.inner.eval_with(state, questions, options))
    }

    /// Evaluate a single question (blocking).
    pub fn eval_one(
        &self,
        state: impl Into<serde_json::Value>,
        question: crate::eval::Question,
    ) -> Result<crate::eval::Answer> {
        self.runtime.block_on(self.inner.eval_one(state, question))
    }

    /// Generate a video from a text prompt (no options).
    pub fn generate_video(&self, prompt: &str) -> Result<Vec<VideoResponse>> {
        self.runtime.block_on(self.inner.generate_video(prompt))
    }

    /// Generate a video with options.
    pub fn generate_video_with(
        &self,
        prompt: &str,
        options: &VideoOptions,
    ) -> Result<Vec<VideoResponse>> {
        self.runtime
            .block_on(self.inner.generate_video_with(prompt, options))
    }

    /// Create an asynchronous video generation job.
    pub fn create_video_job(
        &self,
        prompt: &str,
        options: Option<&VideoOptions>,
    ) -> Result<VideoJob> {
        self.runtime
            .block_on(self.inner.create_video_job(prompt, options))
    }

    /// Fetch the current state of a video generation job.
    pub fn get_video_job(&self, id: &str) -> Result<VideoJob> {
        self.runtime.block_on(self.inner.get_video_job(id))
    }

    /// Download a completed video generation by generation ID.
    pub fn download_video(&self, generation_id: &str) -> Result<VideoResponse> {
        self.runtime
            .block_on(self.inner.download_video(generation_id))
    }

    /// Delete a video generation job and its artifacts.
    pub fn delete_video_job(&self, id: &str) -> Result<()> {
        self.runtime.block_on(self.inner.delete_video_job(id))
    }

    /// Get the provider name.
    pub fn provider_name(&self) -> &str {
        self.inner.provider_name()
    }

    /// Get told when a request is answered by a fallback node; see
    /// [`crate::Client::on_failover`].
    pub fn on_failover(
        mut self,
        hook: impl Fn(&crate::FailoverNotice) + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.on_failover(hook);
        self
    }

    /// The config node that answered the last request; see
    /// [`crate::Client::served_node`].
    pub fn served_node(&self) -> Option<(&str, &crate::config::AiNode)> {
        self.inner.served_node()
    }
}

/// An iterator-based stream for blocking mode.
pub struct BlockingChatStream<'a> {
    stream: crate::types::ChatStream,
    runtime: &'a tokio::runtime::Runtime,
}

impl Iterator for BlockingChatStream<'_> {
    type Item = Result<StreamEvent>;

    fn next(&mut self) -> Option<Self::Item> {
        use futures_util::StreamExt;
        self.runtime.block_on(self.stream.next())
    }
}
