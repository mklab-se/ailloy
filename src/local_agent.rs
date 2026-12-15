//! Local CLI agent integration (Claude, Codex, Copilot).
//!
//! Invokes AI tools installed on the system as subprocesses.

use std::process::Stdio;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use tokio::io::AsyncBufReadExt;
use tokio::process::Command;
use tracing::debug;

use crate::client::Provider;
use crate::error::ClientError;
use crate::types::{ChatOptions, ChatResponse, ChatStream, Message, StreamEvent};

/// Local CLI agents accept a flattened text prompt only; they have no channel
/// for image or file attachments. Reject such messages with an actionable
/// error rather than silently dropping the attachments.
fn ensure_no_attachments(messages: &[Message]) -> Result<()> {
    if messages.iter().any(|m| m.content.has_attachments()) {
        return Err(ClientError::Unsupported(
            "attachments (local agents accept text only; use an API node for attachments)"
                .to_string(),
        )
        .into());
    }
    Ok(())
}

/// Client that delegates to a locally installed AI CLI tool.
pub struct LocalAgentClient {
    binary: String,
}

impl LocalAgentClient {
    /// Create a new local agent client.
    ///
    /// The `binary` should be the name of an executable in PATH (e.g. `claude`, `codex`, `copilot`).
    pub fn new(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// Send a chat message via the local agent's `--print` flag (legacy).
    pub async fn chat(&self, messages: &[Message]) -> Result<ChatResponse> {
        <Self as Provider>::chat(self, messages, None).await
    }

    /// Get the binary name.
    pub fn binary(&self) -> &str {
        &self.binary
    }

    fn build_prompt(messages: &[Message]) -> String {
        messages
            .iter()
            .map(|m| m.content.text())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Build the command arguments for a non-interactive invocation.
    /// Each binary has a different CLI interface:
    /// - `claude`: `claude --print <prompt>`
    /// - `codex`: `codex exec <prompt>`
    /// - `copilot`: `copilot --prompt <prompt>`
    /// - Others: fall back to `<binary> --print <prompt>`
    fn build_command(&self, prompt: &str) -> Command {
        let mut cmd = Command::new(&self.binary);
        match agent_name(&self.binary).as_str() {
            "codex" => {
                cmd.arg("exec").arg(prompt);
            }
            "copilot" => {
                cmd.arg("--prompt").arg(prompt);
            }
            _ => {
                // claude and others use --print
                cmd.arg("--print").arg(prompt);
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

/// Which agent a binary is: `/opt/bin/claude` and `C:\bin\claude.exe` are both `claude`.
pub(crate) fn agent_name(binary: &str) -> String {
    let file = binary.rsplit(['/', '\\']).next().unwrap_or(binary);
    let name = file.to_lowercase();
    let stem = [".exe", ".cmd"].iter().find_map(|e| name.strip_suffix(e));
    stem.unwrap_or(&name).to_string()
}

#[async_trait]
impl Provider for LocalAgentClient {
    fn name(&self) -> &str {
        &self.binary
    }

    async fn chat(
        &self,
        messages: &[Message],
        _options: Option<&ChatOptions>,
    ) -> Result<ChatResponse> {
        ensure_no_attachments(messages)?;
        let prompt = Self::build_prompt(messages);

        debug!(binary = %self.binary, "Sending prompt to local agent");

        let output = self
            .build_command(&prompt)
            .output()
            .await
            .with_context(|| {
                format!(
                    "Failed to execute '{}'. Is it installed and in your PATH?",
                    self.binary
                )
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!("'{}' exited with error: {}", self.binary, stderr);
        }

        let content = String::from_utf8_lossy(&output.stdout).trim().to_string();

        Ok(ChatResponse {
            content,
            model: self.binary.clone(),
            usage: None,
        })
    }

    async fn chat_stream(
        &self,
        messages: &[Message],
        _options: Option<&ChatOptions>,
    ) -> Result<ChatStream> {
        ensure_no_attachments(messages)?;
        let prompt = Self::build_prompt(messages);

        debug!(binary = %self.binary, "Sending streaming prompt to local agent");

        let mut child = self.build_command(&prompt).spawn().with_context(|| {
            format!(
                "Failed to execute '{}'. Is it installed and in your PATH?",
                self.binary
            )
        })?;

        let stdout = child
            .stdout
            .take()
            .context("Failed to capture stdout from local agent")?;

        let binary = self.binary.clone();
        let reader = tokio::io::BufReader::new(stdout);
        let lines = reader.lines();

        let stream = futures_util::stream::unfold(
            (lines, String::new(), binary, Some(child)),
            |(mut lines, mut assembled, binary, mut child)| async move {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        let text = format!("{}\n", line);
                        assembled.push_str(&text);
                        Some((
                            Ok(StreamEvent::Delta(text)),
                            (lines, assembled, binary, child),
                        ))
                    }
                    Ok(None) => {
                        // Wait for process to finish
                        if let Some(ref mut c) = child {
                            let _ = c.wait().await;
                        }
                        if !assembled.is_empty() {
                            let content = assembled.trim().to_string();
                            let response = ChatResponse {
                                content,
                                model: binary.clone(),
                                usage: None,
                            };
                            assembled.clear();
                            Some((
                                Ok(StreamEvent::Done(response)),
                                (lines, assembled, binary, None),
                            ))
                        } else {
                            None
                        }
                    }
                    Err(e) => Some((Err(e.into()), (lines, assembled, binary, child))),
                }
            },
        );

        Ok(Box::pin(stream))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper to extract args from a Command (via Debug format).
    fn command_args(cmd: &Command) -> String {
        format!("{:?}", cmd)
    }

    #[test]
    fn test_build_command_claude() {
        let client = LocalAgentClient::new("claude");
        let cmd = client.build_command("Hello");
        let debug = command_args(&cmd);
        assert!(debug.contains("\"--print\""), "claude should use --print");
        assert!(debug.contains("\"Hello\""));
    }

    #[test]
    fn test_build_command_codex() {
        let client = LocalAgentClient::new("codex");
        let cmd = client.build_command("Hello");
        let debug = command_args(&cmd);
        assert!(
            debug.contains("\"exec\""),
            "codex should use exec subcommand"
        );
        assert!(debug.contains("\"Hello\""));
    }

    #[test]
    fn test_build_command_copilot() {
        let client = LocalAgentClient::new("copilot");
        let cmd = client.build_command("Hello");
        let debug = command_args(&cmd);
        assert!(
            debug.contains("\"--prompt\""),
            "copilot should use --prompt"
        );
        assert!(debug.contains("\"Hello\""));
    }

    #[test]
    fn test_build_command_full_path() {
        let client = LocalAgentClient::new("/usr/local/bin/codex");
        let cmd = client.build_command("Hello");
        let debug = command_args(&cmd);
        assert!(
            debug.contains("\"exec\""),
            "full path codex should use exec"
        );
    }

    #[test]
    fn ensure_no_attachments_rejects_attachments() {
        use crate::types::{ContentPart, MessageContent};

        let msg = Message::user(MessageContent::from(vec![
            ContentPart::Text {
                text: "look".to_string(),
            },
            ContentPart::Image {
                data: vec![1, 2, 3],
                media_type: "image/png".to_string(),
            },
        ]));
        let err = ensure_no_attachments(&[msg]).unwrap_err().to_string();
        assert!(err.contains("attachments"), "err: {err}");
        assert!(err.contains("text only"), "err: {err}");
        assert!(err.contains("API node"), "err: {err}");
    }

    #[test]
    fn ensure_no_attachments_allows_text_only() {
        assert!(ensure_no_attachments(&[Message::user("plain text")]).is_ok());
        assert!(ensure_no_attachments(&[Message::system("sys"), Message::user("hi")]).is_ok());
    }

    #[test]
    fn agent_name_ignores_the_folder_and_windows_extensions() {
        for (binary, name) in [
            ("claude", "claude"),
            ("/opt/bin/claude", "claude"),
            (r"C:\Tools\Codex.exe", "codex"),
            (r"C:\npm\copilot.cmd", "copilot"),
            ("my.agent", "my.agent"),
        ] {
            assert_eq!(agent_name(binary), name, "{binary}");
        }
    }

    #[test]
    fn test_build_command_unknown_binary() {
        let client = LocalAgentClient::new("my-custom-agent");
        let cmd = client.build_command("Hello");
        let debug = command_args(&cmd);
        assert!(
            debug.contains("\"--print\""),
            "unknown binary should fall back to --print"
        );
    }

    #[tokio::test]
    async fn local_agent_does_not_support_eval() {
        let client = LocalAgentClient::new("claude");
        let mut qs = crate::eval::Questions::new();
        qs.insert("q".into(), crate::eval::Question::yes_no("ok?"));
        let err = crate::client::Provider::evaluate(&client, &serde_json::json!("s"), &qs)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("eval"), "{err}");
    }
}
