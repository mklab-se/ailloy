//! Shared configuration entry points for ailloy and consumer projects.
//!
//! Gated behind the `config-tui` feature. Enable/disable, status and node printing, connectivity
//! testing, consent helpers, and the commands to add, edit, remove and discover nodes.
//!
//! The feature and module are named after the full-screen dashboard that was here before 5.0.
//! Today everything is plain lines of text, see [`run_interactive_config`].

use anyhow::{Context, Result};
use colored::Colorize;

use crate::config::{ALL_CAPABILITIES, AiNode, Auth, Capability, Config};
use crate::config_flow::{self, SystemStore};
use crate::prompt::Prompter;

// ---------------------------------------------------------------------------
// Consent
// ---------------------------------------------------------------------------

/// Result of a consent prompt.
#[derive(Debug, Clone, PartialEq)]
pub enum ConsentResult {
    /// User agreed and wants the choice remembered.
    AllowAndRemember,
    /// User agreed for this session only.
    AllowOnce,
    /// User declined.
    Denied,
}

/// Check whether the user has already consented (or declined) for the given key.
pub fn check_consent(config: &Config, key: &str) -> Option<bool> {
    config.consents.get(key).copied()
}

/// Prompt the user for consent to use an external CLI tool.
pub fn prompt_consent(tool_name: &str, description: &str) -> Result<ConsentResult> {
    use std::io::{self, Write};

    println!("Allow ailloy to use {tool_name} to {description}?");
    print!("  [y] yes, and remember   [o] yes, once   [N] no: ");
    io::stdout().flush().ok();

    let mut input = String::new();
    io::stdin()
        .read_line(&mut input)
        .context("failed to read consent response from stdin")?;

    Ok(match input.trim().to_lowercase().as_str() {
        "y" | "yes" => ConsentResult::AllowAndRemember,
        "o" | "once" => ConsentResult::AllowOnce,
        _ => ConsentResult::Denied,
    })
}

/// Ensure consent for an external tool: check existing decision, prompt if needed.
///
/// Returns `true` if the tool may be used, `false` if denied. If
/// `AllowAndRemember`, inserts `true` into `config.consents` (persisted on the
/// next `config.save()`).
pub fn ensure_consent(
    config: &mut Config,
    key: &str,
    tool_name: &str,
    description: &str,
) -> Result<bool> {
    if let Some(allowed) = check_consent(config, key) {
        return Ok(allowed);
    }

    match prompt_consent(tool_name, description)? {
        ConsentResult::AllowAndRemember => {
            config.consents.insert(key.to_string(), true);
            Ok(true)
        }
        ConsentResult::AllowOnce => Ok(true),
        ConsentResult::Denied => Ok(false),
    }
}

// ---------------------------------------------------------------------------
// Enable / disable
// ---------------------------------------------------------------------------

/// Path to the marker file that disables AI for an app.
pub fn disabled_marker_path(app_name: &str) -> Result<std::path::PathBuf> {
    Ok(Config::config_dir()?.join(format!("{}.disabled", app_name)))
}

/// Enable AI features for an app (remove disabled marker).
pub fn enable_ai(app_name: &str) -> Result<()> {
    let path = disabled_marker_path(app_name)?;
    if path.exists() {
        std::fs::remove_file(&path)
            .with_context(|| format!("Failed to remove disabled marker at {}", path.display()))?;
    }
    println!("{} AI enabled for {}", "✓".green().bold(), app_name);
    Ok(())
}

/// Disable AI features for an app (create disabled marker).
pub fn disable_ai(app_name: &str) -> Result<()> {
    let path = disabled_marker_path(app_name)?;
    let dir = Config::config_dir()?;
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("Failed to create config directory {}", dir.display()))?;
    std::fs::write(&path, "")
        .with_context(|| format!("Failed to create disabled marker at {}", path.display()))?;
    println!("{} AI disabled for {}", "✓".green().bold(), app_name);
    Ok(())
}

/// Check whether AI is disabled for an app.
pub fn is_ai_disabled(app_name: &str) -> bool {
    disabled_marker_path(app_name).is_ok_and(|p| p.exists())
}

/// Check whether AI is active (configured and not disabled) for an app.
pub fn is_ai_active(app_name: &str) -> bool {
    if is_ai_disabled(app_name) {
        return false;
    }
    Config::load().is_ok_and(|c| !c.nodes.is_empty())
}

// ---------------------------------------------------------------------------
// Status display
// ---------------------------------------------------------------------------

/// Print AI status for an app, showing each capability's configured node.
pub fn print_ai_status(app_name: &str, capabilities: &[&str]) -> Result<()> {
    let config = Config::load()?;

    println!("{}", "AI Status".bold());
    println!();
    if config.source != crate::config::ConfigSource::Global {
        println!("  {} {}", "Config:".dimmed(), config.source);
        println!(
            "  {}",
            "note: `ailloy ai config` edits the GLOBAL config; edit the local file directly"
                .dimmed()
        );
        println!();
    }

    for &cap_key in capabilities {
        let label = ALL_CAPABILITIES
            .iter()
            .find(|(k, _)| *k == cap_key)
            .map(|(_, l)| *l)
            .unwrap_or(cap_key);

        match config.defaults.get(cap_key) {
            Some(node_id) => {
                if let Some((_, node)) = config.get_node(node_id) {
                    println!(
                        "  {} {}: {} ({}, {})",
                        "✓".green().bold(),
                        label,
                        node_id.bold(),
                        node.provider.to_string().dimmed(),
                        node.detail(),
                    );
                    if let Some(model) = node.model.as_deref().or(node.deployment.as_deref())
                        && let Some(warning) = crate::retirement::retirement_warning(model)
                    {
                        println!("    {} {}", "⚠".yellow().bold(), warning.yellow());
                    }
                    let fallbacks: Vec<&str> = config
                        .fallback_nodes_for(cap_key)
                        .into_iter()
                        .map(|(id, _)| id)
                        .collect();
                    if !fallbacks.is_empty() {
                        println!("    {} {}", "then:".dimmed(), fallbacks.join(", ").dimmed());
                    }
                } else {
                    println!(
                        "  {} {}: {} {}",
                        "✗".red(),
                        label,
                        node_id,
                        "(node not found)".dimmed(),
                    );
                }
            }
            None => {
                println!("  {} {}: {}", "✗".red(), label, "not configured".dimmed(),);
            }
        }
    }

    println!();
    if is_ai_disabled(app_name) {
        println!(
            "  AI is {}. Run '{} ai enable' to re-enable.",
            "disabled".red().bold(),
            app_name,
        );
    } else if config.nodes.is_empty() {
        println!(
            "  No nodes configured. Run '{} ai config' to set up.",
            app_name,
        );
    } else {
        println!("  AI is {}.", "enabled".green().bold());
    }

    Ok(())
}

/// Print detailed information about a single node.
pub fn print_node_info(id: &str, node: &AiNode, config: &Config) {
    println!("{}", id.bold());
    println!("  {} {}", "Provider:".dimmed(), node.provider);
    if let Some(alias) = &node.alias {
        println!("  {} {}", "Alias:".dimmed(), alias);
    }
    if !node.capabilities.is_empty() {
        let caps: Vec<_> = node.capabilities.iter().map(|c| c.to_string()).collect();
        println!("  {} {}", "Capabilities:".dimmed(), caps.join(", "));
    }
    if let Some(model) = &node.model {
        println!("  {} {}", "Model:".dimmed(), model);
    }
    if let Some(endpoint) = &node.endpoint {
        println!("  {} {}", "Endpoint:".dimmed(), endpoint);
    }
    if let Some(deployment) = &node.deployment {
        println!("  {} {}", "Deployment:".dimmed(), deployment);
    }
    if let Some(api_version) = &node.api_version {
        println!("  {} {}", "API version:".dimmed(), api_version);
    }
    if let Some(binary) = &node.binary {
        println!("  {} {}", "Binary:".dimmed(), binary);
    }
    if let Some(project) = &node.project {
        println!("  {} {}", "Project:".dimmed(), project);
    }
    if let Some(location) = &node.location {
        println!("  {} {}", "Location:".dimmed(), location);
    }
    match &node.auth {
        Some(Auth::Env(var)) => println!("  {} env: {}", "Auth:".dimmed(), var),
        Some(Auth::ApiKey(_)) => println!("  {} api_key: ********", "Auth:".dimmed()),
        Some(Auth::Keychain(_)) => println!("  {} OS keychain", "Auth:".dimmed()),
        Some(Auth::AzureCli(_)) => println!("  {} azure_cli", "Auth:".dimmed()),
        Some(Auth::GcloudCli(_)) => println!("  {} gcloud_cli", "Auth:".dimmed()),
        Some(Auth::ManagedIdentity(_)) => println!("  {} managed_identity", "Auth:".dimmed()),
        None => {}
    }
    for (key, value) in node.node_defaults.iter().flatten() {
        println!("  {} {key}={value}", "Parameter:".dimmed());
    }

    // Show if this node is a default for any capability
    for (cap, default_id) in &config.defaults {
        if default_id == id {
            println!("  {} default for '{}'", "★".green().bold(), cap);
        }
    }
}

/// List all configured nodes, grouped by capability.
pub fn print_nodes_list(config: &Config) -> Result<()> {
    if config.nodes.is_empty() {
        println!("{}", "No nodes configured.".dimmed());
        println!("Run {} to add one.", "'ai config add'".bold());
        println!();
        println!("{}", "Available Provider Types".bold());
        println!();
        println!("  {}: OpenAI API (GPT-4o, etc.)", "openai".bold());
        println!(
            "  {}: Anthropic API (Claude Sonnet, etc.)",
            "anthropic".bold()
        );
        println!("  {}: Azure OpenAI Service", "azure-openai".bold());
        println!(
            "  {}: Microsoft Foundry (GPT, Llama, Mistral, etc.)",
            "microsoft-foundry".bold()
        );
        println!("  {}: Google Vertex AI (Gemini, etc.)", "vertex-ai".bold());
        println!("  {}: Local LLMs via Ollama", "ollama".bold());
        println!(
            "  {}: CLI agents (Claude, Codex, Copilot)",
            "local-agent".bold()
        );
        return Ok(());
    }

    print!("{}", nodes_table(config));
    Ok(())
}

/// The configured nodes as text, grouped by capability.
pub(crate) fn nodes_table(config: &Config) -> String {
    use std::fmt::Write;

    let mut out = String::new();
    macro_rules! line {
        ($($arg:tt)*) => {
            // Writing to a string cannot fail.
            let _ = writeln!(out, $($arg)*);
        };
    }

    line!("{}", "Configured Nodes".bold());
    line!();

    for &(cap_key, cap_label) in ALL_CAPABILITIES {
        let default_id = config.defaults.get(cap_key);
        let cap: Capability = cap_key.parse().unwrap();
        let nodes: Vec<_> = config.nodes_for_capability(&cap);

        if nodes.is_empty() {
            continue;
        }

        line!("  {} {}", cap_label.bold(), "Nodes:".dimmed());

        for (id, node) in &nodes {
            let is_default = default_id.is_some_and(|d| d == *id);
            let marker = if is_default {
                " (default)".green().to_string()
            } else {
                String::new()
            };
            let alias = node
                .alias
                .as_ref()
                .map(|a| format!(" [{}]", a))
                .unwrap_or_default();

            line!(
                "    {} ({}, {}){}{}",
                id.bold(),
                node.provider.to_string().dimmed(),
                node.detail(),
                alias.dimmed(),
                marker,
            );
        }
        line!();
    }

    // Show nodes that don't match any capability
    let uncategorized: Vec<_> = config
        .nodes
        .iter()
        .filter(|(_, n)| n.capabilities.is_empty())
        .collect();
    if !uncategorized.is_empty() {
        line!("  {} {}", "Uncategorized".bold(), "Nodes:".dimmed());
        for (id, node) in &uncategorized {
            line!(
                "    {} ({}, {})",
                id.bold(),
                node.provider.to_string().dimmed(),
                node.detail(),
            );
        }
        line!();
    }

    out
}

// ---------------------------------------------------------------------------
// Test chat
// ---------------------------------------------------------------------------

/// Run a test chat message against the default chat node.
pub async fn run_test_chat(app_name: &str, message: Option<String>) -> Result<()> {
    let msg = message.unwrap_or_else(|| "Say hello in one sentence.".to_string());

    if is_ai_disabled(app_name) {
        println!(
            "{} AI is disabled for {}. Run '{} ai enable' to re-enable.",
            "✗".red().bold(),
            app_name,
            app_name
        );
        return Ok(());
    }

    let config = Config::load()?;
    let (node_id, node) = config.default_chat_node()?;

    println!("{}", format!("Testing chat with {}...", node_id).dimmed());

    let client = crate::client::Client::for_config_node(node_id, node)?;
    let response = client.chat(&[crate::types::Message::user(&msg)]).await?;

    println!("{} {}", "✓".green().bold(), response.content);
    Ok(())
}

// ---------------------------------------------------------------------------
// Reset
// ---------------------------------------------------------------------------

/// Delete the global ailloy config file (asks for confirmation on stdin).
pub fn reset_config() -> Result<()> {
    let path = Config::config_path()?;
    if path.exists() {
        if !stdin_confirm("Delete all AI configuration?")? {
            return Ok(());
        }
        std::fs::remove_file(&path)
            .with_context(|| format!("Failed to remove config at {}", path.display()))?;
        println!("{} Configuration reset", "✓".green().bold());
    } else {
        println!("{}", "No configuration file found.".dimmed());
    }
    Ok(())
}

/// A minimal stdin yes/no confirmation (default: no).
fn stdin_confirm(message: &str) -> Result<bool> {
    use std::io::{self, Write};
    print!("{message} [y/N]: ");
    io::stdout().flush().ok();
    let mut input = String::new();
    io::stdin()
        .read_line(&mut input)
        .context("failed to read confirmation from stdin")?;
    Ok(matches!(input.trim().to_lowercase().as_str(), "y" | "yes"))
}

// ---------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------

pub use crate::config_flow::{AddNodeOptions, DiscoverOptions, EditNodeOptions};
pub use crate::node_build::AuthChoice;

/// Let the user configure nodes from a numbered menu: add, edit, remove, set defaults,
/// discover and test.
///
/// Questions are plain lines of text, answered with typed text and Enter, so it works in every
/// shell and terminal. Without a terminal it prints the current status and exits.
///
/// It loads and saves the global config itself. Returns `false`: the caller has nothing further
/// to save.
pub async fn run_interactive_config(
    config: &mut Config,
    capability_columns: &[&str],
) -> Result<bool> {
    // Kept for the stable signature.
    let _ = config;

    let mut p = Prompter::stdio();
    if !p.is_interactive() {
        print_ai_status("ailloy", capability_columns)?;
        println!("\nConfigure with: ailloy ai config add | edit | remove | discover");
        return Ok(false);
    }
    if let Ok(effective) = Config::load()
        && effective.source != crate::config::ConfigSource::Global
    {
        println!(
            "Note: this folder uses its own config ({}). The menu edits the global one.",
            effective.source
        );
    }
    let mut global = Config::load_global()?;
    config_flow::menu_with(&mut global, &mut p, &mut SystemStore).await?;
    Ok(false)
}

/// Add a node by asking for everything, and save the config.
///
/// Returns the node id, or `None` if the user cancelled. Needs a terminal. See [`add_node`] to
/// pass in what is already known.
pub async fn add_node_interactive(config: &mut Config) -> Result<Option<String>> {
    add_node(config, AddNodeOptions::default()).await
}

/// Edit a node by asking about every field, and save the config. Needs a terminal. See
/// [`edit_node`] to pass in the changes.
pub async fn edit_node_interactive(config: &mut Config, id_or_alias: &str) -> Result<()> {
    edit_node(config, id_or_alias, EditNodeOptions::default()).await?;
    Ok(())
}

/// Add a node and save `config` as the global config.
///
/// When `opts` has the provider and everything it requires, nothing is asked. Otherwise the rest
/// is asked for on a terminal, and elsewhere an error lists the missing flags (`--endpoint` and
/// so on), so offer options under those names. Nothing changes on an error.
///
/// Returns the node id, or `None` if the user cancelled.
///
/// ```no_run
/// use ailloy::config::{Config, ProviderKind};
/// use ailloy::config_tui::{AddNodeOptions, add_node};
///
/// # async fn example() -> anyhow::Result<()> {
/// let mut opts = AddNodeOptions::default();
/// opts.provider = Some(ProviderKind::Anthropic);
/// opts.model = Some("claude-sonnet-5-5".into());
/// opts.command_prefix = Some("my-tool ai config".into());
/// let id = add_node(&mut Config::load_global()?, opts).await?;
/// # Ok(())
/// # }
/// ```
pub async fn add_node(config: &mut Config, opts: AddNodeOptions) -> Result<Option<String>> {
    config_flow::add_node_with(config, opts, &mut Prompter::stdio(), &mut SystemStore).await
}

/// Change a node and save `config` as the global config.
///
/// With nothing set in `opts`, every field is asked for on a terminal. A node whose id came from
/// its model, deployment or agent is renamed when that changes; defaults, fallbacks and an API
/// key in the OS keychain follow. Nothing changes on an error.
///
/// Returns the node id after the change, or `None` if the user cancelled.
pub async fn edit_node(
    config: &mut Config,
    id_or_alias: &str,
    opts: EditNodeOptions,
) -> Result<Option<String>> {
    let mut p = Prompter::stdio();
    config_flow::edit_node_with(config, id_or_alias, opts, &mut p, &mut SystemStore).await
}

/// Remove a node, with the defaults and fallbacks that named it, and save `config` as the global
/// config. Asks first unless `yes`. Returns `false` if the user declined.
///
/// `command_prefix` is the command that leads here, for hints, like `my-tool ai config`. `None`
/// means `ailloy ai config`.
pub fn remove_node(
    config: &mut Config,
    id_or_alias: &str,
    yes: bool,
    command_prefix: Option<&str>,
) -> Result<bool> {
    let prefix = command_prefix.unwrap_or(config_flow::DEFAULT_PREFIX);
    let mut p = Prompter::stdio();
    config_flow::remove_node_with(config, id_or_alias, yes, prefix, &mut p, &mut SystemStore)
}

/// Make a node the default for a capability (`chat`, `image`, ...) it has, and save `config` as
/// the global config. Returns the node id.
///
/// `command_prefix` is the command that leads here, for hints, like `my-tool ai config`. `None`
/// means `ailloy ai config`.
pub fn set_default_node(
    config: &mut Config,
    capability: &str,
    id_or_alias: &str,
    command_prefix: Option<&str>,
) -> Result<String> {
    let prefix = command_prefix.unwrap_or(config_flow::DEFAULT_PREFIX);
    let mut p = Prompter::stdio();
    config_flow::set_default_with(
        config,
        capability,
        id_or_alias,
        prefix,
        &mut p,
        &mut SystemStore,
    )
}

/// Look for models the user already has access to, let them pick, and save `config` as the
/// global config. Returns the ids of the added nodes. Existing nodes are never changed.
///
/// Azure is only looked into with the user's consent, which is remembered.
pub async fn discover(config: &mut Config, opts: DiscoverOptions) -> Result<Vec<String>> {
    config_flow::discover_with(config, opts, &mut Prompter::stdio(), &mut SystemStore).await
}

/// Ask for a secret on the terminal without showing it. `None` if the user cancelled.
pub fn prompt_secret(label: &str) -> Result<Option<String>> {
    let mut p = Prompter::stdio();
    let secret = p.secret(label);
    config_flow::unless_cancelled(secret, &mut p)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_check_consent_none() {
        let config = Config::default();
        assert_eq!(check_consent(&config, "azure-cli"), None);
    }

    #[test]
    fn test_check_consent_allowed() {
        let mut config = Config::default();
        config.consents.insert("azure-cli".to_string(), true);
        assert_eq!(check_consent(&config, "azure-cli"), Some(true));
    }

    #[test]
    fn test_check_consent_denied() {
        let mut config = Config::default();
        config.consents.insert("azure-cli".to_string(), false);
        assert_eq!(check_consent(&config, "azure-cli"), Some(false));
    }

    #[test]
    fn ensure_consent_returns_stored_decision_without_prompting() {
        let mut config = Config::default();
        config.consents.insert("azure-cli".to_string(), true);
        assert!(ensure_consent(&mut config, "azure-cli", "az", "discover").unwrap());
        config.consents.insert("azure-cli".to_string(), false);
        assert!(!ensure_consent(&mut config, "azure-cli", "az", "discover").unwrap());
    }

    #[test]
    fn interactive_futures_can_be_spawned() {
        fn assert_send<T: Send>(_: T) {}
        let mut config = Config::default();
        assert_send(run_interactive_config(&mut config, &[]));
        assert_send(add_node_interactive(&mut config));
        assert_send(edit_node_interactive(&mut config, "x"));
        assert_send(discover(&mut config, DiscoverOptions::default()));
    }
}
