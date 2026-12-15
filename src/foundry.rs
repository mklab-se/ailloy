//! Microsoft Foundry client.
//!
//! Supports chat completions and streaming via the Model
//! Inference API (`*.services.ai.azure.com`), images, video, embeddings, and
//! eval on Microsoft decision deployments (`Microsoft-Decision-1.x`) at
//! `/providers/microsoft/v1/systemone`.

use std::process::Stdio;

use anyhow::{Context, Result};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::azure::AzureAuth;
use crate::azure::az_cli_token_from_stdout;
use crate::client::Provider;
use crate::eval::{EvalOptions, EvalResponse, Questions};
use crate::mai_images;
use crate::openai_images::{
    ImageFlavor, build_edits_form, build_generations_body, parse_images_response, wants_edits,
};
use crate::types::{
    ChatOptions, ChatResponse, ChatStream, EmbedOptions, EmbedResponse, ImageOptions,
    ImageResponse, Message, StreamEvent, Usage, VideoJob, VideoOptions, VideoResponse,
};
use crate::typesafe::{SystemOneCall, Vendor, evaluate_systemone};
use crate::video_jobs::VideoJobsApi;

/// Client for Microsoft Foundry (AI Services).
pub struct FoundryClient {
    client: reqwest::Client,
    endpoint: String,
    model: String,
    /// Dated `api-version` for the legacy `/models/...` inference endpoints.
    /// `None` (the default) uses the unified `/openai/v1/` surface.
    api_version: Option<String>,
    auth: AzureAuth,
    /// Config node id, so errors can name the node.
    node_id: Option<String>,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    /// OpenAI Chat Completions message array, built via
    /// [`crate::types::to_openai_wire`]; identical body shape on the v1 and
    /// dated surfaces.
    messages: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Deserialize)]
struct ChatApiResponse {
    choices: Vec<Choice>,
    model: String,
    usage: Option<ApiUsage>,
}

#[derive(Deserialize)]
struct Choice {
    message: MessageContent,
}

#[derive(Deserialize)]
struct MessageContent {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ApiUsage {
    prompt_tokens: u32,
    completion_tokens: u32,
    total_tokens: u32,
}

#[derive(Deserialize)]
struct ApiError {
    error: ApiErrorDetail,
}

#[derive(Deserialize)]
struct ApiErrorDetail {
    message: String,
    #[serde(default)]
    code: Option<String>,
}

// Embedding types
#[derive(Serialize)]
struct EmbedRequest<'a> {
    model: &'a str,
    input: &'a [&'a str],
    #[serde(skip_serializing_if = "Option::is_none")]
    dimensions: Option<u32>,
}

#[derive(Deserialize)]
struct EmbedApiResponse {
    data: Vec<EmbedData>,
    model: String,
    usage: EmbedApiUsage,
}

#[derive(Deserialize)]
struct EmbedData {
    embedding: Vec<f32>,
}

#[derive(Deserialize)]
struct EmbedApiUsage {
    prompt_tokens: u32,
    total_tokens: u32,
}

// Streaming types
#[derive(Deserialize)]
#[allow(dead_code)]
struct StreamChunk {
    choices: Vec<StreamChoice>,
    model: Option<String>,
    usage: Option<ApiUsage>,
}

#[derive(Deserialize)]
struct StreamChoice {
    delta: StreamDelta,
}

#[derive(Deserialize)]
struct StreamDelta {
    content: Option<String>,
}

/// Pick the image request shape for a model/deployment name.
///
/// Mirrors `azure::flavor_for`: Foundry only ever exposes DALL·E or
/// gpt-image style deployments; anything not explicitly named `dall-e*` is
/// treated as a gpt-image deployment (including custom deployment names
/// that don't echo the underlying model).
fn flavor_for(name: &str) -> ImageFlavor {
    if name.starts_with("dall-e") {
        ImageFlavor::DallE
    } else {
        ImageFlavor::AzureGptImage
    }
}

/// Move every image's token usage onto the first image, summed, so a result
/// assembled from several single-image responses reports usage once.
fn sum_usage_onto_first(images: &mut [ImageResponse]) {
    let mut total: Option<Usage> = None;
    for image in images.iter_mut() {
        if let Some(u) = image.usage.take() {
            let t = total.get_or_insert(Usage {
                prompt_tokens: 0,
                completion_tokens: 0,
                total_tokens: 0,
            });
            t.prompt_tokens += u.prompt_tokens;
            t.completion_tokens += u.completion_tokens;
            t.total_tokens += u.total_tokens;
        }
    }
    if let Some(first) = images.first_mut() {
        first.usage = total;
    }
}

impl FoundryClient {
    /// Create a new Microsoft Foundry client on the unified `/openai/v1/`
    /// surface (recommended). Use [`FoundryClient::with_api_version`] for the
    /// legacy dated `/models/...` endpoints.
    pub fn new(endpoint: impl Into<String>, model: impl Into<String>, auth: AzureAuth) -> Self {
        Self {
            client: reqwest::Client::new(),
            endpoint: endpoint.into(),
            model: model.into(),
            api_version: None,
            auth,
            node_id: None,
        }
    }

    /// Create a client pinned to a legacy dated `api-version`
    /// (`/models/chat/completions?api-version=...`).
    pub fn with_api_version(
        endpoint: impl Into<String>,
        model: impl Into<String>,
        api_version: impl Into<String>,
        auth: AzureAuth,
    ) -> Self {
        Self {
            client: reqwest::Client::new(),
            endpoint: endpoint.into(),
            model: model.into(),
            api_version: Some(api_version.into()),
            auth,
            node_id: None,
        }
    }

    /// Name the config node, so errors can point at it.
    pub fn with_node_id(mut self, id: impl Into<String>) -> Self {
        self.node_id = Some(id.into());
        self
    }

    /// Microsoft's System One decision endpoint (Microsoft-Decision models).
    fn decision_url(&self) -> String {
        format!("{}/providers/microsoft/v1/systemone", self.base_url())
    }

    fn base_url(&self) -> String {
        let url = self.endpoint.trim_end_matches('/').to_string();
        // Model Inference API lives on *.services.ai.azure.com, not *.cognitiveservices.azure.com
        url.replace(".cognitiveservices.azure.com", ".services.ai.azure.com")
    }

    fn chat_url(&self) -> String {
        match &self.api_version {
            None => format!("{}/openai/v1/chat/completions", self.base_url()),
            Some(version) => format!(
                "{}/models/chat/completions?api-version={version}",
                self.base_url()
            ),
        }
    }

    fn embed_url(&self) -> String {
        match &self.api_version {
            None => format!("{}/openai/v1/embeddings", self.base_url()),
            Some(version) => format!(
                "{}/models/embeddings?api-version={version}",
                self.base_url()
            ),
        }
    }

    /// Image generation URL. Unlike `chat_url`/`embed_url`, the legacy dated
    /// surface for images uses the `/openai/deployments/{model}/...` path
    /// (like Azure OpenAI), not `/models/...`, since Foundry's image API is
    /// exposed through the Azure OpenAI-compatible surface, with the model
    /// field doubling as the deployment name.
    fn image_url(&self) -> String {
        match &self.api_version {
            None => format!("{}/openai/v1/images/generations", self.base_url()),
            Some(version) => format!(
                "{}/openai/deployments/{}/images/generations?api-version={version}",
                self.base_url(),
                self.model
            ),
        }
    }

    /// Image edits URL; see [`FoundryClient::image_url`] for the v1-vs-dated
    /// path rule.
    fn edits_url(&self) -> String {
        match &self.api_version {
            None => format!("{}/openai/v1/images/edits", self.base_url()),
            Some(version) => format!(
                "{}/openai/deployments/{}/images/edits?api-version={version}",
                self.base_url(),
                self.model
            ),
        }
    }

    /// Model value for v1 request bodies (`None` on dated endpoints, where
    /// the deployment is part of the URL). Mirrors `AzureOpenAiClient::body_model`.
    fn body_model(&self) -> Option<&str> {
        self.api_version.is_none().then_some(self.model.as_str())
    }

    async fn get_auth_header(&self) -> Result<(&'static str, String)> {
        match &self.auth {
            AzureAuth::ApiKey(key) => Ok(("api-key", key.clone())),
            AzureAuth::ManagedIdentity => {
                let token =
                    crate::managed_identity::token(crate::managed_identity::COGNITIVE_SERVICES)
                        .await?;
                Ok(("Authorization", format!("Bearer {}", token)))
            }
            AzureAuth::AzureCli => {
                let output = tokio::process::Command::new(crate::program::resolve("az"))
                    .args([
                        "account",
                        "get-access-token",
                        "--resource",
                        "https://cognitiveservices.azure.com",
                        "--query",
                        "accessToken",
                        "-o",
                        "tsv",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .output()
                    .await
                    .context("Failed to run 'az' CLI. Is Azure CLI installed and authenticated?")?;

                if !output.status.success() {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    anyhow::bail!(
                        "Azure CLI authentication failed: {}. Run 'az login' to authenticate.",
                        stderr.trim()
                    );
                }

                let stdout = String::from_utf8_lossy(&output.stdout);
                let token = az_cli_token_from_stdout(&stdout).ok_or_else(|| {
                    anyhow::anyhow!(
                        "Azure CLI returned no access token. Run 'az login' to authenticate."
                    )
                })?;
                Ok(("Authorization", format!("Bearer {}", token)))
            }
        }
    }

    fn format_api_error(&self, status: u16, body: &str) -> String {
        if let Ok(err) = serde_json::from_str::<ApiError>(body) {
            let code = err.error.code.as_deref().unwrap_or("");
            let msg = &err.error.message;
            match (status, code) {
                (404, _) => {
                    format!(
                        "Microsoft Foundry: model '{}' not found at {} (HTTP 404: {}). \
                         Check that the model is deployed and the endpoint is correct. \
                         Run 'ailloy config' to reconfigure.",
                        self.model, self.endpoint, msg
                    )
                }
                (401, _) | (403, _) => {
                    format!(
                        "Microsoft Foundry: authentication failed (HTTP {}: {}). \
                         Run 'az login' to refresh credentials, or check your API key.",
                        status, msg
                    )
                }
                _ => {
                    format!("Microsoft Foundry API error (HTTP {}): {}", status, msg)
                }
            }
        } else {
            format!("Microsoft Foundry API error (HTTP {}): {}", status, body)
        }
    }

    /// Generate images with an MAI image model on its own `/mai/v1/` surface
    /// (see [`crate::mai_images`]). MAI returns one image per call, so `n`
    /// images take `n` sequential requests; token usage is summed onto the
    /// first image.
    async fn generate_mai_images(
        &self,
        prompt: &str,
        options: Option<&ImageOptions>,
    ) -> Result<Vec<ImageResponse>> {
        if let Some(opts) = options {
            mai_images::validate(&self.model, opts)?;
        }
        let (header_name, header_value) = self.get_auth_header().await?;
        let edits = wants_edits(options);
        let url = if edits {
            mai_images::edits_url(&self.base_url())
        } else {
            mai_images::generations_url(&self.base_url())
        };

        let mut images: Vec<ImageResponse> = Vec::new();
        for _ in 0..mai_images::request_count(options) {
            debug!(url = %url, "Sending MAI image request to Microsoft Foundry");
            let request = self.client.post(&url).header(header_name, &header_value);
            let response = if edits {
                // `wants_edits` only returns true when `options` is `Some`.
                let opts = options.expect("wants_edits(true) implies options is Some");
                let form = mai_images::build_edits_form(&self.model, prompt, opts).await?;
                request.multipart(form).send().await
            } else {
                let body = mai_images::build_generations_body(&self.model, prompt, options);
                request.json(&body).send().await
            }
            .context("Failed to send MAI image request to Microsoft Foundry")?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                return Err(crate::error::api_error(
                    status.as_u16(),
                    &body,
                    self.format_api_error(status.as_u16(), &body).to_string(),
                ));
            }
            let body = response
                .text()
                .await
                .context("Failed to read Microsoft Foundry image response")?;
            images.extend(parse_images_response(&body, options.and_then(|o| o.size))?);
        }

        sum_usage_onto_first(&mut images);
        Ok(images)
    }

    /// Build a [`VideoJobsApi`] scoped to this client's endpoint and
    /// api-version, using the given auth header.
    fn video_api(&self, header: (&'static str, String)) -> VideoJobsApi<'_> {
        VideoJobsApi {
            client: &self.client,
            base: self.base_url(),
            api_version: self.api_version.as_deref(),
            header,
        }
    }
}

#[async_trait]
impl Provider for FoundryClient {
    fn name(&self) -> &str {
        "microsoft-foundry"
    }

    async fn evaluate(
        &self,
        state: &serde_json::Value,
        questions: &Questions,
    ) -> Result<EvalResponse> {
        self.evaluate_with(state, questions, &EvalOptions::default())
            .await
    }

    /// Eval on a Microsoft decision deployment (`Microsoft-Decision-1.x`).
    /// The node's model is the deployment name.
    async fn evaluate_with(
        &self,
        state: &serde_json::Value,
        questions: &Questions,
        options: &EvalOptions,
    ) -> Result<EvalResponse> {
        let auth = self.get_auth_header().await?;
        evaluate_systemone(
            &SystemOneCall {
                client: &self.client,
                vendor: Vendor::Microsoft,
                url: self.decision_url(),
                auth,
                model: &self.model,
                node_id: self.node_id.as_deref(),
            },
            state,
            questions,
            options,
        )
        .await
    }

    async fn chat(
        &self,
        messages: &[Message],
        options: Option<&ChatOptions>,
    ) -> Result<ChatResponse> {
        let url = self.chat_url();
        debug!(url = %url, model = %self.model, "Sending chat request to Microsoft Foundry");

        let (header_name, header_value) = self.get_auth_header().await?;

        let wire_messages = crate::types::to_openai_wire(messages);
        let mut temperature = options.and_then(|o| o.temperature);
        let response = loop {
            let request = ChatRequest {
                model: &self.model,
                messages: wire_messages.clone(),
                max_completion_tokens: options.and_then(|o| o.max_tokens),
                temperature,
                stream: false,
                stream_options: None,
                response_format: options
                    .and_then(|o| o.response_format.as_ref())
                    .map(|f| f.to_openai_value()),
            };

            let response = self
                .client
                .post(&url)
                .header(header_name, &header_value)
                .json(&request)
                .send()
                .await
                .context("Failed to send request to Microsoft Foundry")?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                if temperature.is_some()
                    && crate::types::is_sampling_rejection(status.as_u16(), &body)
                {
                    debug!("model rejected sampling parameters; retrying without temperature");
                    temperature = None;
                    continue;
                }
                return Err(crate::error::api_error(
                    status.as_u16(),
                    &body,
                    self.format_api_error(status.as_u16(), &body).to_string(),
                ));
            }
            break response;
        };

        let api_response: ChatApiResponse = response
            .json()
            .await
            .context("Failed to parse Microsoft Foundry API response")?;

        let content = api_response
            .choices
            .first()
            .and_then(|c| c.message.content.clone())
            .unwrap_or_default();

        Ok(ChatResponse {
            content,
            model: api_response.model,
            usage: api_response.usage.map(|u| Usage {
                prompt_tokens: u.prompt_tokens,
                completion_tokens: u.completion_tokens,
                total_tokens: u.total_tokens,
            }),
        })
    }

    async fn chat_stream(
        &self,
        messages: &[Message],
        options: Option<&ChatOptions>,
    ) -> Result<ChatStream> {
        let url = self.chat_url();
        debug!(url = %url, model = %self.model, "Sending streaming chat request to Microsoft Foundry");

        let (header_name, header_value) = self.get_auth_header().await?;

        let wire_messages = crate::types::to_openai_wire(messages);
        let mut temperature = options.and_then(|o| o.temperature);
        let response = loop {
            let request = ChatRequest {
                model: &self.model,
                messages: wire_messages.clone(),
                max_completion_tokens: options.and_then(|o| o.max_tokens),
                temperature,
                stream: true,
                // usage in the final chunk; supported on the v1 surface
                stream_options: self.api_version.is_none().then_some(StreamOptions {
                    include_usage: true,
                }),
                response_format: options
                    .and_then(|o| o.response_format.as_ref())
                    .map(|f| f.to_openai_value()),
            };

            let response = self
                .client
                .post(&url)
                .header(header_name, &header_value)
                .json(&request)
                .send()
                .await
                .context("Failed to send streaming request to Microsoft Foundry")?;

            let status = response.status();
            if !status.is_success() {
                let body = response.text().await.unwrap_or_default();
                if temperature.is_some()
                    && crate::types::is_sampling_rejection(status.as_u16(), &body)
                {
                    debug!(
                        "model rejected sampling parameters; retrying stream without temperature"
                    );
                    temperature = None;
                    continue;
                }
                return Err(crate::error::api_error(
                    status.as_u16(),
                    &body,
                    self.format_api_error(status.as_u16(), &body).to_string(),
                ));
            }
            break response;
        };

        let model = self.model.clone();
        let byte_stream = response.bytes_stream();

        let stream = futures_util::stream::unfold(
            (
                byte_stream,
                String::new(),
                String::new(),
                model,
                None::<Usage>,
            ),
            |(mut byte_stream, mut buffer, mut assembled, model, mut usage)| async move {
                loop {
                    while let Some(newline_pos) = buffer.find('\n') {
                        let line = buffer[..newline_pos].trim().to_string();
                        buffer = buffer[newline_pos + 1..].to_string();

                        if line.is_empty() {
                            continue;
                        }

                        if let Some(data) = line.strip_prefix("data: ") {
                            if data == "[DONE]" {
                                let response = ChatResponse {
                                    content: std::mem::take(&mut assembled),
                                    model: model.clone(),
                                    usage: usage.take(),
                                };
                                return Some((
                                    Ok(StreamEvent::Done(response)),
                                    (byte_stream, buffer, assembled, model, usage),
                                ));
                            }

                            if let Ok(chunk) = serde_json::from_str::<StreamChunk>(data) {
                                if let Some(u) = chunk.usage {
                                    usage = Some(Usage {
                                        prompt_tokens: u.prompt_tokens,
                                        completion_tokens: u.completion_tokens,
                                        total_tokens: u.total_tokens,
                                    });
                                }
                                if let Some(choice) = chunk.choices.first()
                                    && let Some(text) = &choice.delta.content
                                    && !text.is_empty()
                                {
                                    assembled.push_str(text);
                                    return Some((
                                        Ok(StreamEvent::Delta(text.clone())),
                                        (byte_stream, buffer, assembled, model, usage),
                                    ));
                                }
                            }
                        }
                    }

                    match byte_stream.next().await {
                        Some(Ok(bytes)) => {
                            buffer.push_str(&String::from_utf8_lossy(&bytes));
                        }
                        Some(Err(e)) => {
                            return Some((
                                Err(e.into()),
                                (byte_stream, buffer, assembled, model, usage),
                            ));
                        }
                        None => {
                            if !assembled.is_empty() {
                                let response = ChatResponse {
                                    content: assembled.clone(),
                                    model: model.clone(),
                                    usage: usage.take(),
                                };
                                assembled.clear();
                                return Some((
                                    Ok(StreamEvent::Done(response)),
                                    (byte_stream, buffer, assembled, model, usage),
                                ));
                            }
                            return None;
                        }
                    }
                }
            },
        );

        Ok(Box::pin(stream))
    }

    async fn generate_images(
        &self,
        prompt: &str,
        options: Option<&ImageOptions>,
    ) -> Result<Vec<ImageResponse>> {
        if mai_images::is_mai_image_model(&self.model) {
            return self.generate_mai_images(prompt, options).await;
        }

        let (header_name, header_value) = self.get_auth_header().await?;
        let flavor = flavor_for(&self.model);

        let response = if wants_edits(options) {
            // `wants_edits` only returns true when `options` is `Some` with
            // non-empty `reference_images`.
            let opts = options.expect("wants_edits(true) implies options is Some");
            let url = self.edits_url();
            debug!(url = %url, "Sending image edit request to Microsoft Foundry");

            let form = build_edits_form(self.body_model(), prompt, opts).await?;
            self.client
                .post(&url)
                .header(header_name, &header_value)
                .multipart(form)
                .send()
                .await
                .context("Failed to send image edit request to Microsoft Foundry")?
        } else {
            let url = self.image_url();
            debug!(url = %url, "Sending image generation request to Microsoft Foundry");

            let body = build_generations_body(self.body_model(), prompt, options, flavor)?;
            self.client
                .post(&url)
                .header(header_name, &header_value)
                .json(&body)
                .send()
                .await
                .context("Failed to send image generation request to Microsoft Foundry")?
        };

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(crate::error::api_error(
                status.as_u16(),
                &body,
                self.format_api_error(status.as_u16(), &body).to_string(),
            ));
        }

        let body = response
            .text()
            .await
            .context("Failed to read Microsoft Foundry image response")?;

        parse_images_response(&body, options.and_then(|o| o.size))
    }

    async fn embed(&self, texts: &[&str], options: Option<&EmbedOptions>) -> Result<EmbedResponse> {
        let url = self.embed_url();
        debug!(url = %url, model = %self.model, count = texts.len(), "Sending embedding request to Microsoft Foundry");

        let (header_name, header_value) = self.get_auth_header().await?;

        let request = EmbedRequest {
            model: &self.model,
            input: texts,
            dimensions: options.and_then(|o| o.dimensions),
        };

        let response = self
            .client
            .post(&url)
            .header(header_name, &header_value)
            .json(&request)
            .send()
            .await
            .context("Failed to send embedding request to Microsoft Foundry")?;

        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            return Err(crate::error::api_error(
                status.as_u16(),
                &body,
                self.format_api_error(status.as_u16(), &body).to_string(),
            ));
        }

        let api_response: EmbedApiResponse = response
            .json()
            .await
            .context("Failed to parse Microsoft Foundry embedding response")?;

        Ok(EmbedResponse {
            embeddings: api_response.data.into_iter().map(|d| d.embedding).collect(),
            model: api_response.model,
            usage: Some(Usage {
                prompt_tokens: api_response.usage.prompt_tokens,
                completion_tokens: 0,
                total_tokens: api_response.usage.total_tokens,
            }),
        })
    }

    async fn create_video_job(
        &self,
        prompt: &str,
        options: Option<&VideoOptions>,
    ) -> Result<VideoJob> {
        if let Some(options) = options {
            options.validate()?;
        }
        debug!(model = %self.model, "Creating video generation job on Microsoft Foundry");
        let header = self.get_auth_header().await?;
        self.video_api(header)
            .create(&self.model, prompt, options)
            .await
    }

    async fn get_video_job(&self, id: &str) -> Result<VideoJob> {
        let header = self.get_auth_header().await?;
        self.video_api(header).get(id).await
    }

    async fn download_video(&self, generation_id: &str) -> Result<VideoResponse> {
        let header = self.get_auth_header().await?;
        self.video_api(header).download(generation_id).await
    }

    async fn delete_video_job(&self, id: &str) -> Result<()> {
        let header = self.get_auth_header().await?;
        self.video_api(header).delete(id).await
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn decision_url_uses_the_microsoft_provider_path() {
        let c = FoundryClient::new(
            "https://res.cognitiveservices.azure.com/",
            "Decision-1.1",
            AzureAuth::AzureCli,
        );
        assert_eq!(
            c.decision_url(),
            "https://res.services.ai.azure.com/providers/microsoft/v1/systemone"
        );
    }

    use super::*;

    #[test]
    fn test_embed_response_parsing() {
        let json = r#"{"data":[{"embedding":[0.1,0.2,0.3],"index":0}],"model":"text-embedding-3-large","usage":{"prompt_tokens":5,"total_tokens":5}}"#;
        let response: EmbedApiResponse = serde_json::from_str(json).unwrap();
        assert_eq!(response.data.len(), 1);
        assert_eq!(response.data[0].embedding, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn chat_request_embeds_wire_messages() {
        use crate::types::{ContentPart, Message, MessageContent};

        // Text-only regression: content stays a plain string in the body.
        let text_req = ChatRequest {
            model: "claude-sonnet-5",
            messages: crate::types::to_openai_wire(&[Message::user("hello")]),
            max_completion_tokens: None,
            temperature: None,
            stream: false,
            stream_options: None,
            response_format: None,
        };
        let json = serde_json::to_value(&text_req).unwrap();
        assert_eq!(
            json["messages"],
            serde_json::json!([{"role": "user", "content": "hello"}])
        );

        // Attachment message embeds the typed content array.
        let content = MessageContent::from(vec![
            ContentPart::Text {
                text: "see".to_string(),
            },
            ContentPart::File {
                data: b"hi".to_vec(),
                media_type: "application/pdf".to_string(),
                filename: "doc.pdf".to_string(),
            },
        ]);
        let file_req = ChatRequest {
            model: "claude-sonnet-5",
            messages: crate::types::to_openai_wire(&[Message::user(content)]),
            max_completion_tokens: None,
            temperature: None,
            stream: false,
            stream_options: None,
            response_format: None,
        };
        let json = serde_json::to_value(&file_req).unwrap();
        assert_eq!(json["messages"][0]["content"][1]["type"], "file");
        assert_eq!(
            json["messages"][0]["content"][1]["file"]["filename"],
            "doc.pdf"
        );
        assert_eq!(
            json["messages"][0]["content"][1]["file"]["file_data"],
            "data:application/pdf;base64,aGk="
        );
    }
}

#[cfg(test)]
mod v1_surface_tests {
    use super::*;
    use crate::azure::AzureAuth;

    #[test]
    fn default_uses_unified_v1_and_normalizes_host() {
        let c = FoundryClient::new(
            "https://acct.cognitiveservices.azure.com",
            "claude-sonnet-5",
            AzureAuth::AzureCli,
        );
        assert_eq!(
            c.chat_url(),
            "https://acct.services.ai.azure.com/openai/v1/chat/completions"
        );
        assert_eq!(
            c.embed_url(),
            "https://acct.services.ai.azure.com/openai/v1/embeddings"
        );
        assert_eq!(
            c.image_url(),
            "https://acct.services.ai.azure.com/openai/v1/images/generations"
        );
        assert_eq!(
            c.edits_url(),
            "https://acct.services.ai.azure.com/openai/v1/images/edits"
        );
        assert_eq!(
            c.body_model(),
            Some("claude-sonnet-5"),
            "v1 bodies carry the model as deployment name"
        );
    }

    #[test]
    fn dated_api_version_uses_legacy_models_path() {
        let c = FoundryClient::with_api_version(
            "https://acct.services.ai.azure.com",
            "m",
            "2024-05-01-preview",
            AzureAuth::AzureCli,
        );
        assert_eq!(
            c.chat_url(),
            "https://acct.services.ai.azure.com/models/chat/completions?api-version=2024-05-01-preview"
        );
    }

    #[test]
    fn dated_api_version_uses_legacy_deployments_path_for_images() {
        // Unlike chat/embed (which use /models/... on the dated surface),
        // the legacy image endpoints follow the Azure OpenAI-style
        // /openai/deployments/{model}/... path.
        let c = FoundryClient::with_api_version(
            "https://acct.services.ai.azure.com",
            "gpt-image-1-deployment",
            "2024-05-01-preview",
            AzureAuth::AzureCli,
        );
        assert_eq!(
            c.image_url(),
            "https://acct.services.ai.azure.com/openai/deployments/gpt-image-1-deployment/images/generations?api-version=2024-05-01-preview"
        );
        assert_eq!(
            c.edits_url(),
            "https://acct.services.ai.azure.com/openai/deployments/gpt-image-1-deployment/images/edits?api-version=2024-05-01-preview"
        );
        assert_eq!(c.body_model(), None, "legacy bodies must not carry model");
    }

    #[test]
    fn flavor_for_selects_dalle_for_dalle_deployments() {
        assert!(matches!(flavor_for("dall-e-3"), ImageFlavor::DallE));
        assert!(matches!(flavor_for("dall-e-2"), ImageFlavor::DallE));
    }

    #[test]
    fn flavor_for_selects_azure_gpt_image_for_everything_else() {
        assert!(matches!(
            flavor_for("gpt-image-1"),
            ImageFlavor::AzureGptImage
        ));
        assert!(matches!(
            flavor_for("my-custom-deployment"),
            ImageFlavor::AzureGptImage
        ));
    }

    #[test]
    fn wants_edits_routes_to_edits_url_when_reference_images_present() {
        use crate::types::ImageOptions;

        let c = FoundryClient::new(
            "https://acct.services.ai.azure.com",
            "gpt-image-1",
            AzureAuth::AzureCli,
        );
        let opts = ImageOptions::builder()
            .reference_image(std::path::PathBuf::from("ref.png"))
            .build();
        assert!(wants_edits(Some(&opts)));
        // The routing decision itself just picks which URL function to call;
        // confirm both resolve to the expected distinct endpoints.
        assert!(c.edits_url().ends_with("/images/edits"));
        assert!(c.image_url().ends_with("/images/generations"));
        assert_ne!(c.edits_url(), c.image_url());
    }

    #[test]
    fn no_reference_images_routes_to_generations_url() {
        use crate::types::ImageOptions;

        assert!(!wants_edits(None));
        assert!(!wants_edits(Some(&ImageOptions::default())));
    }

    #[test]
    fn sum_usage_onto_first_aggregates_and_clears_the_rest() {
        let image = |usage: Option<(u32, u32)>| ImageResponse {
            data: vec![],
            width: 1024,
            height: 1024,
            format: crate::types::ImageFormat::Png,
            revised_prompt: None,
            usage: usage.map(|(p, c)| Usage {
                prompt_tokens: p,
                completion_tokens: c,
                total_tokens: p + c,
            }),
        };
        let mut images = vec![image(Some((2, 1024))), image(Some((3, 576))), image(None)];
        sum_usage_onto_first(&mut images);
        let usage = images[0].usage.as_ref().unwrap();
        assert_eq!(usage.prompt_tokens, 5);
        assert_eq!(usage.completion_tokens, 1600);
        assert_eq!(usage.total_tokens, 1605);
        assert!(images[1].usage.is_none());
        assert!(images[2].usage.is_none());

        let mut none = vec![image(None)];
        sum_usage_onto_first(&mut none);
        assert!(none[0].usage.is_none());
    }

    #[test]
    fn mai_urls_ignore_dated_api_version_and_normalize_host() {
        let c = FoundryClient::with_api_version(
            "https://acct.cognitiveservices.azure.com/",
            "MAI-Image-2.6-Flash",
            "2024-05-01-preview",
            AzureAuth::ApiKey("k".into()),
        );
        assert_eq!(
            mai_images::generations_url(&c.base_url()),
            "https://acct.services.ai.azure.com/mai/v1/images/generations"
        );
    }

    #[test]
    fn video_api_builds_urls_from_client_base_and_api_version() {
        let c = FoundryClient::new(
            "https://acct.cognitiveservices.azure.com",
            "sora-2",
            AzureAuth::AzureCli,
        );
        let api = c.video_api(("Authorization", "Bearer test".to_string()));
        assert_eq!(
            api.videos_url(),
            "https://acct.services.ai.azure.com/openai/v1/videos"
        );
        assert_eq!(
            api.video_url("video_1"),
            "https://acct.services.ai.azure.com/openai/v1/videos/video_1"
        );

        let c = FoundryClient::with_api_version(
            "https://acct.services.ai.azure.com",
            "sora-2",
            "2025-04-01-preview",
            AzureAuth::AzureCli,
        );
        let api = c.video_api(("Authorization", "Bearer test".to_string()));
        assert_eq!(
            api.videos_url(),
            "https://acct.services.ai.azure.com/openai/v1/videos?api-version=2025-04-01-preview"
        );
    }
}
