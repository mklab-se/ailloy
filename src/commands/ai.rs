use anyhow::{Context, Result};
use colored::Colorize;

use ailloy::config::{ALL_CAPABILITY_KEYS, Capability, Config};
use ailloy::config_tui::{self, AddNodeOptions, AuthChoice, DiscoverOptions, EditNodeOptions};

use crate::cli::{AiCommands, AiConfigCommands, DiscoverArgs, NodeCommands, NodeFlags};

pub async fn run(command: Option<AiCommands>) -> Result<()> {
    match command {
        None => config_tui::print_ai_status("ailloy", ALL_CAPABILITY_KEYS),
        Some(AiCommands::Config { command }) => run_config(command).await,
        Some(AiCommands::Test { message, all }) => {
            if all {
                run_test_all().await
            } else {
                config_tui::run_test_chat("ailloy", message).await
            }
        }
        Some(AiCommands::Enable) => config_tui::enable_ai("ailloy"),
        Some(AiCommands::Disable) => config_tui::disable_ai("ailloy"),
        Some(AiCommands::Status) => config_tui::print_ai_status("ailloy", ALL_CAPABILITY_KEYS),
        Some(AiCommands::Skill { emit, reference }) => {
            crate::commands::skill::run(emit, reference);
            Ok(())
        }
    }
}

async fn run_config(command: Option<AiConfigCommands>) -> Result<()> {
    match command {
        None => {
            let mut config = Config::load_global()?;
            config_tui::run_interactive_config(&mut config, ALL_CAPABILITY_KEYS).await?;
            Ok(())
        }
        Some(AiConfigCommands::Add {
            provider,
            node,
            force,
        }) => {
            let mut opts = AddNodeOptions::default();
            opts.provider = provider;
            opts.force = force;
            opts.key = read_key(&node)?;
            opts.model = node.model;
            opts.endpoint = node.endpoint;
            opts.deployment = node.deployment;
            opts.api_version = node.api_version;
            opts.binary = node.binary;
            opts.project = node.project;
            opts.location = node.location;
            opts.auth = node.auth;
            opts.alias = node.alias;
            opts.capabilities = node.capabilities;
            opts.default_for = node.default_for;
            opts.node_defaults = node.set;
            config_tui::add_node(&mut Config::load_global()?, opts).await?;
            Ok(())
        }
        Some(AiConfigCommands::Edit {
            id,
            node,
            unset,
            no_alias,
        }) => {
            let mut opts = EditNodeOptions::default();
            opts.key = read_key(&node)?;
            opts.model = node.model;
            opts.endpoint = node.endpoint;
            opts.deployment = node.deployment;
            opts.api_version = node.api_version;
            opts.binary = node.binary;
            opts.project = node.project;
            opts.location = node.location;
            opts.auth = node.auth;
            opts.alias = node.alias;
            opts.clear_alias = no_alias;
            opts.capabilities = node.capabilities;
            opts.default_for = node.default_for;
            opts.node_defaults = node.set;
            opts.unset_node_defaults = unset;
            config_tui::edit_node(&mut Config::load_global()?, &id, opts).await?;
            Ok(())
        }
        Some(AiConfigCommands::Remove { id, yes }) => run_remove_node(&id, yes),
        Some(AiConfigCommands::DeleteNode { id }) => run_remove_node(&id, true),
        Some(AiConfigCommands::SetKey { id }) => run_set_key(&id).await,
        Some(AiConfigCommands::InitLocal { extends_global }) => run_init_local(extends_global),
        Some(AiConfigCommands::Default { capability, id }) => {
            run_set_default(capability.config_key(), &id)
        }
        Some(AiConfigCommands::SetDefault { node_name, task }) => {
            run_set_default(task.config_key(), &node_name)
        }
        Some(AiConfigCommands::List) => {
            let config = Config::load()?;
            config_tui::print_nodes_list(&config)
        }
        Some(AiConfigCommands::Show { node: Some(id) }) => run_show_node(&id),
        Some(AiConfigCommands::Show { node: None }) => super::config_cmd::run_show(),
        Some(AiConfigCommands::Discover(args)) => run_discover(args).await,
        Some(AiConfigCommands::Set { key, value }) => super::config_cmd::run_set(&key, &value),
        Some(AiConfigCommands::Get { key }) => super::config_cmd::run_get(&key),
        Some(AiConfigCommands::Unset { key }) => super::config_cmd::run_unset(&key),
        Some(AiConfigCommands::Reset) => config_tui::reset_config(),
    }
}

/// The API key piped in with `--key-stdin`, or typed unseen when stdin is the terminal.
fn read_key(flags: &NodeFlags) -> Result<Option<String>> {
    use std::io::IsTerminal;
    if !flags.key_stdin {
        return Ok(None);
    }
    if std::io::stdin().is_terminal() {
        let key = config_tui::prompt_secret("API key")?;
        return key.map(Some).context("no API key given, nothing saved");
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .context("failed to read the API key from stdin")?;
    // PowerShell may put a byte order mark in front of piped text.
    let key = line.trim_start_matches('\u{feff}').trim();
    if key.is_empty() {
        anyhow::bail!("--key-stdin got nothing on stdin, pipe the API key in");
    }
    Ok(Some(key.to_string()))
}

fn run_remove_node(id_or_alias: &str, yes: bool) -> Result<()> {
    config_tui::remove_node(&mut Config::load_global()?, id_or_alias, yes, None)?;
    Ok(())
}

fn run_set_default(capability: &str, node_id: &str) -> Result<()> {
    config_tui::set_default_node(&mut Config::load_global()?, capability, node_id, None)?;
    Ok(())
}

pub async fn run_discover(args: DiscoverArgs) -> Result<()> {
    let mut opts = DiscoverOptions::default();
    // No source named means all of them.
    opts.azure = args.azure && !args.all;
    opts.local = args.local && !args.all;
    opts.env = args.env && !args.all;
    opts.subscription = args.subscription;
    opts.resource = args.resource;
    opts.add_all = args.add_all;
    config_tui::discover(&mut Config::load_global()?, opts).await?;
    Ok(())
}

fn run_show_node(id_or_alias: &str) -> Result<()> {
    let config = Config::load()?;
    let (canonical_id, node) = config
        .get_node(id_or_alias)
        .with_context(|| format!("Node '{}' not found", id_or_alias))?;
    config_tui::print_node_info(canonical_id, node, &config);
    Ok(())
}

// ---------------------------------------------------------------------------
// Backward-compat: handle old `ailloy nodes` subcommand
// ---------------------------------------------------------------------------

pub async fn run_legacy_nodes(cmd: NodeCommands) -> Result<()> {
    eprintln!(
        "{}",
        "Note: 'ailloy nodes' is deprecated, use 'ailloy ai config' instead."
            .yellow()
            .dimmed()
    );

    match cmd {
        NodeCommands::List => {
            let config = Config::load()?;
            config_tui::print_nodes_list(&config)
        }
        NodeCommands::Add => {
            let mut config = Config::load_global()?;
            config_tui::add_node_interactive(&mut config).await?;
            Ok(())
        }
        NodeCommands::Edit { id } => {
            let mut config = Config::load_global()?;
            config_tui::edit_node_interactive(&mut config, &id).await
        }
        NodeCommands::Remove { id } => run_remove_node(&id, true),
        NodeCommands::Default {
            capability,
            node_id,
        } => {
            if let Some(id) = node_id {
                run_set_default(&capability, &id)
            } else {
                let config = Config::load_global()?;
                match config.defaults.get(&capability) {
                    Some(id) => println!("{}: {}", capability, id.bold()),
                    None => println!("{}: {}", capability, "(not set)".dimmed()),
                }
                Ok(())
            }
        }
        NodeCommands::Show { id } => run_show_node(&id),
    }
}

/// Store a node's API key in the OS keychain and switch its auth to keychain.
async fn run_set_key(id_or_alias: &str) -> Result<()> {
    use std::io::IsTerminal;
    let mut config = Config::load_global()?;
    let (id, _) = config.get_node(id_or_alias).with_context(|| {
        format!(
            "node '{id_or_alias}' is not in the global config. Add it with `ailloy ai config add`, \
             or if it comes from a .ailloy.yaml, change it there"
        )
    })?;
    let id = id.to_string();
    if !std::io::stdin().is_terminal() {
        anyhow::bail!(
            "set-key asks for the key in a terminal. To pipe it in, use: \
             ailloy ai config edit {id} --auth keychain --key-stdin"
        );
    }
    let Some(key) = config_tui::prompt_secret(&format!("API key for {id}"))? else {
        return Ok(());
    };
    let mut opts = EditNodeOptions::default();
    opts.auth = Some(AuthChoice::Keychain);
    opts.key = Some(key);
    config_tui::edit_node(&mut config, &id, opts).await?;
    Ok(())
}

/// Ping every configured node: 1-token chat for chat-capable nodes, a one-question
/// eval for eval-only nodes (TypeSafe), a tiny embed for embedding-capable ones. Exit code 1 when any node fails.
async fn run_test_all() -> Result<()> {
    use std::time::Instant;
    let config = Config::load()?;
    if config.nodes.is_empty() {
        println!("No nodes configured. Run `ailloy ai config` to add one.");
        return Ok(());
    }
    let mut failures = 0usize;
    for (id, node) in &config.nodes {
        let started = Instant::now();
        let result: Result<String> = if node.capabilities.contains(&Capability::Chat) {
            match ailloy::Client::with_node(id) {
                Ok(client) => {
                    let options = ailloy::ChatOptions::builder().max_tokens(8).build();
                    client
                        .chat_with(
                            &[ailloy::Message::user("Reply with the single word: ok")],
                            &options,
                        )
                        .await
                        .map(|_| "chat".to_string())
                }
                Err(e) => Err(e),
            }
        } else if node.capabilities.contains(&Capability::Embedding) {
            match ailloy::Client::with_node(id) {
                Ok(client) => client
                    .embed_one("ping")
                    .await
                    .map(|_| "embedding".to_string()),
                Err(e) => Err(e),
            }
        } else if node.capabilities.contains(&Capability::Eval) {
            match ailloy::Client::with_node(id) {
                Ok(client) => client
                    .eval_one(
                        "The sky is blue.",
                        ailloy::Question::yes_no("Does the text mention a color?"),
                    )
                    .await
                    .map(|_| "eval".to_string()),
                Err(e) => Err(e),
            }
        } else {
            println!("  {} {} (no testable capability)", "-".dimmed(), id);
            continue;
        };
        match result {
            Ok(kind) => println!(
                "  {} {} ({kind}, {} ms)",
                "✓".green().bold(),
                id.bold(),
                started.elapsed().as_millis()
            ),
            Err(e) => {
                failures += 1;
                println!("  {} {}: {e:#}", "✗".red().bold(), id.bold());
            }
        }
    }
    if failures > 0 {
        anyhow::bail!("{failures} node(s) failed");
    }
    Ok(())
}

/// Write a starter `.ailloy.yaml` for folder-local configuration.
fn run_init_local(extends_global: bool) -> Result<()> {
    let path = std::path::Path::new(".ailloy.yaml");
    if path.exists() {
        anyhow::bail!(".ailloy.yaml already exists in this directory");
    }
    let content = if extends_global {
        "# Folder-local ailloy configuration for this repository.\n\
         # `extends: global` merges these entries OVER the machine-wide config;\n\
         # remove it to make this file the complete configuration here.\n\
         extends: global\n\
         defaults:\n\
         #  chat: openai/gpt-5.4-mini\n\
         nodes: {}\n"
    } else {
        "# Folder-local ailloy configuration for this repository.\n\
         # The closest .ailloy.yaml wins entirely: only the nodes and defaults\n\
         # in this file exist here (the machine-wide config is ignored, except\n\
         # tool consents). Add `extends: global` to merge instead.\n\
         nodes:\n\
         #  openai/gpt-5.4-mini:\n\
         #    provider: openai\n\
         #    model: gpt-5.4-mini\n\
         #    auth:\n\
         #      env: OPENAI_API_KEY\n\
         #    capabilities: [chat]\n\
         defaults: {}\n"
    };
    std::fs::write(path, content)?;
    println!(
        "{} wrote .ailloy.yaml ({}). Commit it to share the setup, or add it to .gitignore to keep it personal",
        "✓".green().bold(),
        if extends_global {
            "extends global"
        } else {
            "replaces global here"
        }
    );
    Ok(())
}
