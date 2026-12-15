//! The configuration flows: add, edit, remove, set default, discover, and the menu over them.
//!
//! Each takes what the caller already knows as options, asks for the rest when someone is there
//! to answer, and changes the config only once everything checked out.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use colored::Colorize;

use crate::azure_discover::{self, AzCognitiveAccount, AzDeployment};
use crate::client::Client;
use crate::config::{
    ALL_CAPABILITY_KEYS, AiNode, Auth, Capability, Config, ProviderKind, consent_keys,
};
use crate::config_tui::nodes_table;
use crate::discover::{self, DiscoveredNode};
use crate::eval::Question;
use crate::node_actions;
use crate::node_build::{
    AuthChoice, Field, LOCAL_AGENT_BINARIES, NodeDraft, PROVIDER_ORDER, auth_choices, field_rules,
    join, node_id,
};
use crate::params;
use crate::prompt::{Cancelled, LineSource, Prompter};
use crate::types::Message;

pub(crate) const DEFAULT_PREFIX: &str = "ailloy ai config";

/// What to configure when adding a node. Start from `Default` and set what is known.
///
/// When the provider and everything it requires is set, nothing is asked. Otherwise the rest is
/// asked for on a terminal, and an error lists the missing flags elsewhere.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct AddNodeOptions {
    pub provider: Option<ProviderKind>,
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    /// The local agent to run: `claude`, `codex` or `copilot`.
    pub binary: Option<String>,
    /// The Google Cloud project.
    pub project: Option<String>,
    pub location: Option<String>,
    /// How to authenticate. Unset means the provider's recommended way.
    pub auth: Option<AuthChoice>,
    /// The API key for `ApiKey` and `Keychain` auth. Read it from stdin or a prompt, never from
    /// a command-line flag, which would leave it in the shell's history.
    pub key: Option<String>,
    pub alias: Option<String>,
    /// Empty means the usual ones for the model.
    pub capabilities: Vec<Capability>,
    /// Capabilities to make the node the default for. It also becomes the default for those of
    /// its capabilities that have none yet.
    pub default_for: Vec<Capability>,
    /// Default parameters, like `("image.quality", "high")`.
    pub node_defaults: Vec<(String, String)>,
    /// Replace a node that already has the same id.
    pub force: bool,
    /// The command that leads here, for hints. Unset means `ailloy ai config`.
    pub command_prefix: Option<String>,
}

/// What to change on a node. Start from `Default` and set what should change.
///
/// With nothing set, every field is asked for on a terminal, showing its current value.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct EditNodeOptions {
    pub model: Option<String>,
    pub endpoint: Option<String>,
    pub deployment: Option<String>,
    pub api_version: Option<String>,
    pub binary: Option<String>,
    pub project: Option<String>,
    pub location: Option<String>,
    pub auth: Option<AuthChoice>,
    /// A new API key for `ApiKey` and `Keychain` auth, see [`AddNodeOptions::key`].
    pub key: Option<String>,
    pub alias: Option<String>,
    /// Remove the alias.
    pub clear_alias: bool,
    /// Replaces the node's capabilities. Empty means no change.
    pub capabilities: Vec<Capability>,
    /// Capabilities to make the node the default for.
    pub default_for: Vec<Capability>,
    /// Default parameters to set, like `("image.quality", "high")`.
    pub node_defaults: Vec<(String, String)>,
    /// Default parameters to remove.
    pub unset_node_defaults: Vec<String>,
    /// The command that leads here, for hints. Unset means `ailloy ai config`.
    pub command_prefix: Option<String>,
}

impl EditNodeOptions {
    /// Whether anything is set to change.
    pub fn has_changes(&self) -> bool {
        [
            &self.model,
            &self.endpoint,
            &self.deployment,
            &self.api_version,
            &self.binary,
            &self.project,
            &self.location,
            &self.key,
            &self.alias,
        ]
        .iter()
        .any(|v| v.is_some())
            || self.auth.is_some()
            || self.clear_alias
            || !self.capabilities.is_empty()
            || !self.default_for.is_empty()
            || !self.node_defaults.is_empty()
            || !self.unset_node_defaults.is_empty()
    }
}

/// Where the flows keep what they produce: the config file and the API keys.
pub(crate) trait Store: Send {
    fn save(&mut self, config: &Config) -> Result<()>;
    /// The stored API key of a node, `None` only when there is none.
    fn key(&mut self, node_id: &str) -> Result<Option<String>>;
    fn set_key(&mut self, node_id: &str, key: &str) -> Result<()>;
    fn delete_key(&mut self, node_id: &str);
    /// The `.ailloy.yaml` that comes before the global config in the current folder.
    fn local_config(&self) -> Option<PathBuf>;
}

/// The global config file and the OS keychain.
pub(crate) struct SystemStore;

impl Store for SystemStore {
    fn save(&mut self, config: &Config) -> Result<()> {
        config.save()
    }

    #[cfg(feature = "keychain")]
    fn key(&mut self, node_id: &str) -> Result<Option<String>> {
        stored_key(node_id, crate::config::keychain_secret(node_id))
    }

    /// Without keychain support there is no key to carry along.
    #[cfg(not(feature = "keychain"))]
    fn key(&mut self, _node_id: &str) -> Result<Option<String>> {
        Ok(None)
    }

    #[cfg(feature = "keychain")]
    fn set_key(&mut self, node_id: &str, key: &str) -> Result<()> {
        crate::config::set_keychain_secret(node_id, key)
    }

    #[cfg(not(feature = "keychain"))]
    fn set_key(&mut self, node_id: &str, _key: &str) -> Result<()> {
        bail!(
            "cannot store the API key of '{node_id}': this build has no keychain support. \
             Choose another auth method, for example env or api-key"
        )
    }

    fn delete_key(&mut self, _node_id: &str) {
        #[cfg(feature = "keychain")]
        let _ = crate::config::delete_keychain_secret(_node_id);
    }

    fn local_config(&self) -> Option<PathBuf> {
        let dir = std::env::current_dir().ok()?;
        let (_, path) = Config::load_local_from(&dir).ok()??;
        Some(path)
    }
}

/// Tell "there is no key" from "the keychain cannot be read", which must not pass for it.
#[cfg(feature = "keychain")]
fn stored_key(node_id: &str, read: Result<String>) -> Result<Option<String>> {
    match read {
        Ok(key) => Ok(Some(key)),
        Err(e) if matches!(e.downcast_ref(), Some(keyring::Error::NoEntry)) => Ok(None),
        Err(e) => bail!(
            "cannot read the API key of '{node_id}' from the OS keychain, so nothing was changed. \
             Unlock the keychain and try again ({})",
            e.root_cause()
        ),
    }
}

/// Save the config together with the API key that goes with it, a node id and the key. When the
/// config cannot be saved, the keychain is put back as it was.
fn save_with_key(config: &Config, key: Option<(&str, &str)>, store: &mut dyn Store) -> Result<()> {
    let Some((id, key)) = key else {
        return store.save(config);
    };
    let before = store.key(id)?;
    store.set_key(id, key)?;
    let Err(error) = store.save(config) else {
        return Ok(());
    };
    match before {
        Some(old) => {
            if let Err(e) = store.set_key(id, &old) {
                bail!(
                    "{error:#}. The API key of '{id}' in the OS keychain was already replaced and \
                     could not be put back ({e:#}), so store it again"
                );
            }
        }
        None => store.delete_key(id),
    }
    Err(error)
}

/// The commands change the global config. Say so where another one comes first.
fn say_local_config<R: LineSource, W: Write>(
    p: &mut Prompter<R, W>,
    store: &dyn Store,
) -> Result<()> {
    if let Some(path) = store.local_config() {
        p.say(format_args!(
            "  Note: this changed the global config, but {} comes first in this folder.",
            path.display()
        ))?;
    }
    Ok(())
}

pub(crate) fn prefix(command_prefix: &Option<String>) -> &str {
    command_prefix.as_deref().unwrap_or(DEFAULT_PREFIX)
}

fn done(message: std::fmt::Arguments<'_>) -> String {
    format!("{} {message}", "✓".green().bold())
}

/// Turn a cancelled flow into `None` with a note. Other errors pass through.
pub(crate) fn unless_cancelled<T, R: LineSource, W: Write>(
    result: Result<T>,
    p: &mut Prompter<R, W>,
) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.is::<Cancelled>() => {
            p.say("Cancelled, nothing saved.")?;
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------
// Add
// ---------------------------------------------------------------------------

pub(crate) async fn add_node_with<R: LineSource, W: Write>(
    config: &mut Config,
    opts: AddNodeOptions,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<Option<String>> {
    let added = add(config, opts, p, store).await;
    unless_cancelled(added, p)
}

async fn add<R: LineSource, W: Write>(
    config: &mut Config,
    opts: AddNodeOptions,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<String> {
    let prefix = prefix(&opts.command_prefix);
    // Before any question, so a typo does not cost the user their answers.
    for (key, value) in &opts.node_defaults {
        check_parameter(key, value)?;
    }

    let provider = match &opts.provider {
        Some(provider) => provider.clone(),
        None if p.is_interactive() => {
            let names: Vec<String> = PROVIDER_ORDER.iter().map(|p| p.to_string()).collect();
            PROVIDER_ORDER[p.choose("Provider", &names, None)?].clone()
        }
        None => bail!(
            "which provider? Run '{prefix} add <provider>' with one of: {}",
            join(&PROVIDER_ORDER)
        ),
    };
    let possible = provider.supported_capabilities();
    check_parameters_fit(&opts.node_defaults, &provider, &possible)?;
    let mut draft = NodeDraft {
        model: opts.model.clone(),
        endpoint: opts.endpoint.clone(),
        deployment: opts.deployment.clone(),
        api_version: opts.api_version.clone(),
        binary: opts.binary.clone(),
        project: opts.project.clone(),
        location: opts.location.clone(),
        auth: opts.auth,
        key: opts.key.clone(),
        alias: opts.alias.clone(),
        capabilities: opts.capabilities.clone(),
        ..NodeDraft::new(provider)
    };
    draft.check_applicable()?;

    // Everything needed was given: a plain command, nothing to ask.
    let guided = p.is_interactive() && (opts.provider.is_none() || !draft.missing().is_empty());
    if guided && !offer_discovery(config, &mut draft, p, store).await? {
        ask_connection(&mut draft, p)?;
    }
    if draft.missing().is_empty() {
        let id = draft_id(&draft)?;
        if let Some(alias) = &opts.alias {
            check_alias(config, alias, Some(&id))?;
        }
        let existing = config.nodes.get(&id);
        if existing.is_some() && !opts.force {
            if !guided {
                bail!(
                    "node '{id}' already exists. Change it with '{prefix} edit {id}', \
                     or replace it with --force"
                );
            }
            if !p.confirm(&format!("{id} is already configured. Replace it?"), false)? {
                return Err(Cancelled.into());
            }
        }
        if guided {
            ask_auth(&mut draft, p)?;
            ask_capabilities(&mut draft, &opts.capabilities, p)?;
            if opts.alias.is_none() {
                let current = existing.and_then(|node| node.alias.as_deref());
                draft.alias = ask_alias(config, Some((&id, current)), p)?;
            }
        }
    }
    let needs_key = draft.auth.is_some_and(AuthChoice::needs_key) && draft.key.is_none();
    if needs_key && p.is_interactive() {
        draft.key = Some(p.secret("API key")?);
    } else if needs_key || !draft.missing().is_empty() {
        let mut missing: Vec<&str> = draft.missing().iter().map(|f| f.flag()).collect();
        if needs_key {
            missing.push("--key-stdin (and pipe the API key in)");
        }
        bail!(
            "missing {}. Example: {prefix} add {}",
            missing.join(", "),
            example_arguments(&draft.provider)
        );
    }

    let (id, mut node) = draft.build()?;
    check_parameters_fit(&opts.node_defaults, &node.provider, &node.capabilities)?;
    for (key, value) in &opts.node_defaults {
        node.node_defaults
            .get_or_insert_default()
            .insert(key.clone(), value.clone());
    }
    // Work on a copy, so that an error leaves the caller's config as it was.
    let mut next = config.clone();
    let mut cleared = Vec::new();
    let mut old_auth = None;
    if let Some(old) = config.nodes.get(&id) {
        old_auth = old.auth.clone();
        node_actions::replace_node(&mut next, &id, &id, node.clone())?;
        cleared = node_actions::drop_lost_capabilities(&mut next, &id, &old.capabilities);
    }
    let mut became_default = node_actions::upsert_node(&mut next, id.clone(), node.clone());
    let mut wanted: Vec<Capability> = opts.default_for.clone();
    if guided && wanted.is_empty() {
        for cap in &node.capabilities {
            match next.defaults.get(cap.config_key()) {
                Some(current) if *current != id => {
                    let question = format!("Make it the default for {cap} (now {current})?");
                    if p.confirm(&question, false)? {
                        wanted.push(cap.clone());
                    }
                }
                _ => {}
            }
        }
    }
    make_default(&mut next, &id, &wanted, &mut became_default)?;

    let key = match (draft.auth, &draft.key) {
        (Some(AuthChoice::Keychain), Some(key)) => Some((id.as_str(), key.trim())),
        _ => None,
    };
    save_with_key(&next, key, store)?;
    *config = next;

    let alias = match &node.alias {
        Some(alias) => format!(" (alias: {alias})"),
        None => String::new(),
    };
    p.say(done(format_args!(
        "Added {id}{alias} for {}",
        join(&node.capabilities)
    )))?;
    say_defaults(&became_default, &id, p)?;
    say_cleared(&cleared, prefix, p)?;
    if !matches!(node.auth, Some(Auth::Keychain(_))) {
        say_key_left(&id, old_auth.as_ref(), p)?;
    }
    say_local_config(p, store)?;
    // The test command talks to the default chat node of the config that applies here.
    if config.defaults.get("chat") == Some(&id) && store.local_config().is_none() {
        let app = prefix.strip_suffix(" config").unwrap_or(prefix);
        p.say(format_args!("  Test it: {app} test"))?;
    }
    Ok(id)
}

/// The id the node will get, once its required fields are known.
fn draft_id(draft: &NodeDraft) -> Result<String> {
    let mut probe = draft.clone();
    // Only the id matters here.
    probe.auth = None;
    probe.key = None;
    probe.capabilities.clear();
    Ok(probe.build()?.0)
}

fn example_arguments(provider: &ProviderKind) -> String {
    let mut example = provider.to_string();
    for rule in field_rules(provider) {
        if rule.required && rule.default.is_none() {
            let value = rule.field.flag().trim_start_matches('-');
            example.push_str(&format!(" {} <{value}>", rule.field));
        }
    }
    example
}

// ---------------------------------------------------------------------------
// Questions
// ---------------------------------------------------------------------------

fn label(field: Field, hint: Option<&str>) -> String {
    match hint {
        Some(hint) => format!("{}, {hint}", field.label()),
        None => field.label().to_string(),
    }
}

/// Ask for the connection fields that have no value yet.
fn ask_connection<R: LineSource, W: Write>(
    draft: &mut NodeDraft,
    p: &mut Prompter<R, W>,
) -> Result<()> {
    for rule in field_rules(&draft.provider) {
        if draft.get(rule.field).is_some() {
            continue;
        }
        let label = label(rule.field, rule.hint);
        let value = if rule.field == Field::Binary {
            Some(ask_binary(None, p)?)
        } else if rule.required || rule.default.is_some() {
            Some(p.text(&label, rule.default)?)
        } else {
            p.optional(&label, None)?
        };
        draft.set(rule.field, value);
    }
    Ok(())
}

fn ask_binary<R: LineSource, W: Write>(
    current: Option<&str>,
    p: &mut Prompter<R, W>,
) -> Result<String> {
    let mut names: Vec<String> = LOCAL_AGENT_BINARIES.iter().map(|b| b.to_string()).collect();
    // One at a path of its own can be kept.
    if let Some(own) = current.filter(|c| !LOCAL_AGENT_BINARIES.contains(c)) {
        names.push(own.to_string());
    }
    let current = names.iter().position(|b| Some(b.as_str()) == current);
    Ok(names[p.choose(Field::Binary.label(), &names, current)?].clone())
}

fn ask_auth<R: LineSource, W: Write>(draft: &mut NodeDraft, p: &mut Prompter<R, W>) -> Result<()> {
    let choices = auth_choices(&draft.provider);
    if draft.auth.is_none() && !choices.is_empty() {
        draft.auth = Some(match choices {
            [only] => *only,
            _ => {
                let lines: Vec<String> = choices
                    .iter()
                    .map(|c| c.describe(&draft.provider))
                    .collect();
                choices[p.choose("Authentication", &lines, Some(0))?]
            }
        });
    }
    // Right after picking the method, where a key is what people expect to paste.
    if draft.auth.is_some_and(AuthChoice::needs_key) && draft.key.is_none() {
        draft.key = Some(p.secret("API key")?);
    }
    Ok(())
}

/// Ask what the node can do, unless `given` already says so.
fn ask_capabilities<R: LineSource, W: Write>(
    draft: &mut NodeDraft,
    given: &[Capability],
    p: &mut Prompter<R, W>,
) -> Result<()> {
    let supported = draft.provider.supported_capabilities();
    if !given.is_empty() || supported.len() == 1 {
        return Ok(());
    }
    let current = if draft.capabilities.is_empty() {
        draft.usual_capabilities()
    } else {
        draft.capabilities.clone()
    };
    let question = format!("Capabilities, any of {}", join(&supported));
    loop {
        let answer = p.text(&question, Some(&join(&current)))?;
        let parsed: Result<Vec<Capability>, String> = answer
            .split([',', ' '])
            .filter(|part| !part.is_empty())
            .map(|part| part.to_ascii_lowercase().parse())
            .collect();
        match parsed {
            Ok(caps)
                if caps
                    .iter()
                    .all(|c| supported.contains(c) || current.contains(c)) =>
            {
                draft.capabilities = caps;
                return Ok(());
            }
            _ => p.say(format_args!(
                "  {} nodes can do: {}.",
                draft.provider,
                join(&supported)
            ))?,
        }
    }
}

/// Ask for an alias until it is free. `own` is the node being edited and its alias.
fn ask_alias<R: LineSource, W: Write>(
    config: &Config,
    own: Option<(&str, Option<&str>)>,
    p: &mut Prompter<R, W>,
) -> Result<Option<String>> {
    loop {
        let alias = p.optional("Alias, a short name", own.and_then(|(_, alias)| alias))?;
        let Some(alias) = alias else { return Ok(None) };
        match check_alias(config, &alias, own.map(|(id, _)| id)) {
            Ok(()) => return Ok(Some(alias)),
            Err(e) => p.say(format_args!("  {e}"))?,
        }
    }
}

// ---------------------------------------------------------------------------
// Checks shared by add and edit
// ---------------------------------------------------------------------------

/// Fail when `alias` already leads to another node than `own`.
fn check_alias(config: &Config, alias: &str, own: Option<&str>) -> Result<()> {
    match config.resolve_node(alias) {
        Some(owner) if Some(owner) != own => {
            bail!("'{alias}' already refers to node '{owner}', pick another alias")
        }
        _ => Ok(()),
    }
}

fn check_parameter(key: &str, value: &str) -> Result<()> {
    let def = params::lookup(key).ok_or_else(|| {
        let known: Vec<&str> = params::PARAMS.iter().map(|d| d.key).collect();
        anyhow!("unknown parameter '{key}'. Valid: {}", join(&known))
    })?;
    params::validate_value(def, value).map_err(|e| anyhow!(e))
}

/// Fail when a given parameter would have no effect on a node like this.
fn check_parameters_fit(
    given: &[(String, String)],
    provider: &ProviderKind,
    capabilities: &[Capability],
) -> Result<()> {
    let keys = |caps: &[Capability]| -> Vec<&str> {
        let defs = params::params_for(provider, caps);
        defs.iter().map(|d| d.key).collect()
    };
    for (key, _) in given {
        if !keys(&provider.supported_capabilities()).contains(&key.as_str()) {
            bail!(
                "{provider} nodes have no '{key}' parameter. Valid: {}",
                join(&keys(capabilities))
            );
        }
        if !keys(capabilities).contains(&key.as_str()) {
            bail!(
                "'{key}' has no effect on a node set up for {}. Valid: {}. If the model can do \
                 more, list all it can do with --capability",
                join(capabilities),
                join(&keys(capabilities))
            );
        }
    }
    Ok(())
}

/// Make `id` the default for every capability in `wanted`, noting them in `became_default`.
fn make_default(
    config: &mut Config,
    id: &str,
    wanted: &[Capability],
    became_default: &mut Vec<String>,
) -> Result<()> {
    for cap in wanted {
        let key = cap.config_key();
        node_actions::set_capability_default(config, key, id)?;
        if !became_default.iter().any(|k| k == key) {
            became_default.push(key.to_string());
        }
    }
    Ok(())
}

fn say_defaults<R: LineSource, W: Write>(
    capabilities: &[String],
    id: &str,
    p: &mut Prompter<R, W>,
) -> Result<()> {
    for cap in capabilities {
        p.say(done(format_args!("Default for {cap}: {id}")))?;
    }
    Ok(())
}

fn find_node(
    config: &Config,
    id_or_alias: &str,
    prefix: &str,
    store: &dyn Store,
) -> Result<(String, AiNode)> {
    if let Some((id, node)) = config.get_node(id_or_alias) {
        return Ok((id.to_string(), node.clone()));
    }
    match store.local_config() {
        Some(path) => bail!(
            "node '{id_or_alias}' is not in the global config, which this command changes. \
             If it is in {}, change it in that file",
            path.display()
        ),
        None => bail!("node '{id_or_alias}' not found, see '{prefix} list'"),
    }
}

// ---------------------------------------------------------------------------
// Edit
// ---------------------------------------------------------------------------

pub(crate) async fn edit_node_with<R: LineSource, W: Write>(
    config: &mut Config,
    id_or_alias: &str,
    opts: EditNodeOptions,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<Option<String>> {
    let edited = edit(config, id_or_alias, opts, p, store);
    unless_cancelled(edited, p)
}

fn edit<R: LineSource, W: Write>(
    config: &mut Config,
    id_or_alias: &str,
    opts: EditNodeOptions,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<String> {
    let prefix = prefix(&opts.command_prefix);
    let (old_id, base) = find_node(config, id_or_alias, prefix, store)?;
    for (key, value) in &opts.node_defaults {
        check_parameter(key, value)?;
    }

    let mut draft = NodeDraft::from_node(&base);
    if opts.has_changes() {
        for (field, value) in [
            (Field::Model, &opts.model),
            (Field::Endpoint, &opts.endpoint),
            (Field::Deployment, &opts.deployment),
            (Field::ApiVersion, &opts.api_version),
            (Field::Binary, &opts.binary),
            (Field::Project, &opts.project),
            (Field::Location, &opts.location),
        ] {
            if value.is_some() {
                draft.set(field, value.clone());
            }
        }
        draft.auth = opts.auth;
        draft.key = opts.key.clone();
        if let Some(alias) = &opts.alias {
            check_alias(config, alias, Some(&old_id))?;
            draft.alias = Some(alias.clone());
        }
        if opts.clear_alias {
            draft.alias = None;
        }
        if !opts.capabilities.is_empty() {
            draft.capabilities = opts.capabilities.clone();
        }
    } else if p.is_interactive() {
        p.say(format_args!(
            "Editing {old_id}. Press Enter to keep a value."
        ))?;
        ask_changes(config, &old_id, &base, &mut draft, p)?;
    } else {
        bail!("nothing to change, pass flags (see '{prefix} edit --help')");
    }

    // A key changing hands: typed now, already stored, or moved out of the config file.
    let switching_to_key = draft.auth.is_some_and(AuthChoice::needs_key)
        && !matches!(
            (draft.auth, &base.auth),
            (Some(AuthChoice::ApiKey), Some(Auth::ApiKey(_)))
        );
    let mut stored_key_used = false;
    if switching_to_key && draft.key.is_none() {
        let known = match &base.auth {
            Some(Auth::ApiKey(key)) => Some(key.clone()),
            _ => {
                let stored = store.key(&old_id)?;
                stored_key_used = stored.is_some();
                stored
            }
        };
        draft.key = match known {
            Some(key) => Some(key),
            _ if p.is_interactive() => Some(p.secret("API key")?),
            _ => bail!(
                "missing --key-stdin: {} auth needs an API key, pipe it in",
                join(&draft.auth.into_iter().collect::<Vec<_>>())
            ),
        };
    }

    let (derived_id, mut node) = draft.build_onto(&base)?;
    check_parameters_fit(&opts.node_defaults, &node.provider, &node.capabilities)?;
    // Only an id that came from the model, deployment or agent follows it.
    let id = if node_id(&base) == old_id {
        derived_id
    } else {
        old_id.clone()
    };
    for (key, value) in &opts.node_defaults {
        node.node_defaults
            .get_or_insert_default()
            .insert(key.clone(), value.clone());
    }
    for key in &opts.unset_node_defaults {
        let removed = node.node_defaults.as_mut().and_then(|d| d.remove(key));
        if removed.is_none() {
            bail!("parameter '{key}' is not set on '{old_id}', see '{prefix} show {old_id}'");
        }
    }
    if node.node_defaults.as_ref().is_some_and(|d| d.is_empty()) {
        node.node_defaults = None;
    }

    let mut next = config.clone();
    node_actions::replace_node(&mut next, &old_id, &id, node.clone())?;
    let cleared = node_actions::drop_lost_capabilities(&mut next, &id, &base.capabilities);
    let mut became_default = Vec::new();
    make_default(&mut next, &id, &opts.default_for, &mut became_default)?;

    let renamed = id != old_id;
    let in_keychain = matches!(node.auth, Some(Auth::Keychain(_)));
    let key = match &draft.key {
        Some(key) if in_keychain => Some(key.trim().to_string()),
        None if in_keychain && renamed => store.key(&old_id)?,
        _ => None,
    };
    let key_missing = in_keychain && renamed && key.is_none();
    save_with_key(&next, key.as_deref().map(|key| (id.as_str(), key)), store)?;
    *config = next;
    if renamed && in_keychain && !key_missing {
        store.delete_key(&old_id);
    }

    if renamed {
        p.say(done(format_args!(
            "Renamed {old_id} to {id}, defaults and fallbacks follow"
        )))?;
    }
    p.say(done(format_args!("Updated {id}")))?;
    say_defaults(&became_default, &id, p)?;
    say_cleared(&cleared, prefix, p)?;
    if stored_key_used {
        p.say(format_args!(
            "  Uses the API key that was already in the OS keychain. \
             To replace it: {prefix} set-key {id}"
        ))?;
    }
    if !in_keychain {
        say_key_left(&old_id, base.auth.as_ref(), p)?;
    }
    if key_missing {
        p.say(format_args!(
            "  No API key in the keychain for it yet. Store one: {prefix} set-key {id}"
        ))?;
    }
    say_local_config(p, store)?;
    Ok(id)
}

/// Walk every field, showing the current value as the default.
fn ask_changes<R: LineSource, W: Write>(
    config: &Config,
    id: &str,
    base: &AiNode,
    draft: &mut NodeDraft,
    p: &mut Prompter<R, W>,
) -> Result<()> {
    for rule in field_rules(&draft.provider) {
        let current = draft.get(rule.field).map(str::to_string);
        let value = if rule.field == Field::Binary {
            Some(ask_binary(current.as_deref(), p)?)
        } else if rule.required || rule.default.is_some() {
            let default = current.as_deref().or(rule.default);
            Some(p.text(rule.field.label(), default)?)
        } else {
            p.optional(rule.field.label(), current.as_deref())?
        };
        draft.set(rule.field, value);
    }

    let choices = auth_choices(&draft.provider);
    if choices.len() > 1 {
        let current = base.auth.as_ref().map(AuthChoice::of);
        let mut lines: Vec<String> = choices
            .iter()
            .map(|c| c.describe(&draft.provider))
            .collect();
        let selected = choices.iter().position(|c| Some(*c) == current);
        if selected.is_none() {
            lines.push("keep it as it is".to_string());
        }
        let selected = selected.unwrap_or(choices.len());
        let picked = p.choose("Authentication", &lines, Some(selected))?;
        if picked != selected {
            draft.auth = Some(choices[picked]);
        } else if current.is_some_and(AuthChoice::needs_key)
            && p.confirm("Replace the stored API key?", false)?
        {
            draft.key = Some(p.secret("API key")?);
        }
    }
    ask_capabilities(draft, &[], p)?;
    draft.alias = ask_alias(config, Some((id, base.alias.as_deref())), p)?;
    Ok(())
}

/// A node that no longer needs its API key leaves it in the keychain. Say so, as it is easily
/// forgotten there.
fn say_key_left<R: LineSource, W: Write>(
    id: &str,
    old_auth: Option<&Auth>,
    p: &mut Prompter<R, W>,
) -> Result<()> {
    if matches!(old_auth, Some(Auth::Keychain(_))) {
        p.say(format_args!(
            "  Its API key is still in the OS keychain (service 'ailloy', account '{id}')."
        ))?;
    }
    Ok(())
}

fn say_cleared<R: LineSource, W: Write>(
    cleared: &[String],
    prefix: &str,
    p: &mut Prompter<R, W>,
) -> Result<()> {
    if !cleared.is_empty() {
        p.say(format_args!(
            "  No longer used as {}. Pick another: {prefix} default <capability> <node>",
            cleared.join(", ")
        ))?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Remove and default
// ---------------------------------------------------------------------------

pub(crate) fn remove_node_with<R: LineSource, W: Write>(
    config: &mut Config,
    id_or_alias: &str,
    yes: bool,
    prefix: &str,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<bool> {
    let (id, node) = find_node(config, id_or_alias, prefix, store)?;
    if !yes {
        if !p.is_interactive() {
            bail!("pass --yes to remove '{id}' without being asked");
        }
        let answer = p.confirm(&format!("Remove {id}?"), false);
        if !unless_cancelled(answer, p)?.unwrap_or(false) {
            return Ok(false);
        }
    }
    let mut next = config.clone();
    let cleared = node_actions::delete_node(&mut next, &id)?;
    store.save(&next)?;
    *config = next;
    p.say(done(format_args!("Removed {id}")))?;
    say_cleared(&cleared, prefix, p)?;
    say_key_left(&id, node.auth.as_ref(), p)?;
    say_local_config(p, store)?;
    Ok(true)
}

pub(crate) fn set_default_with<R: LineSource, W: Write>(
    config: &mut Config,
    capability: &str,
    id_or_alias: &str,
    prefix: &str,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<String> {
    let cap: Capability = capability.parse().map_err(|e: String| anyhow!(e))?;
    let (id, node) = find_node(config, id_or_alias, prefix, store)?;
    if !node.provider.supports_capability(&cap) && !node.has_capability(&cap) {
        bail!(
            "{} nodes cannot do {cap}, pick another node than '{id}'",
            node.provider
        );
    }
    if !node.has_capability(&cap) {
        let caps = join(&node.capabilities);
        bail!(
            "node '{id}' is set up for {caps}, not {cap}. If the model can do it, add it: \
             {prefix} edit {id} {} --capability {cap}",
            node.capabilities
                .iter()
                .map(|c| format!("--capability {c}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    let mut next = config.clone();
    next.set_default(cap.config_key(), &id);
    store.save(&next)?;
    *config = next;
    say_defaults(&[cap.to_string()], &id, p)?;
    say_local_config(p, store)?;
    Ok(id)
}

// ---------------------------------------------------------------------------
// Discover
// ---------------------------------------------------------------------------

/// Where to look for nodes, and what to do with them. Start from `Default`.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct DiscoverOptions {
    /// Look for Azure OpenAI and Microsoft Foundry deployments with the Azure CLI.
    pub azure: bool,
    /// Look for local agents and Ollama models.
    pub local: bool,
    /// Look for API keys in the environment.
    pub env: bool,
    /// The Azure subscription, by id or name. Unset means asking, or the Azure CLI's current one.
    pub subscription: Option<String>,
    /// The Azure resource, by name. Unset means asking, or all of them.
    pub resource: Option<String>,
    /// Add everything new without asking.
    pub add_all: bool,
    /// The command that leads here, for hints. Unset means `ailloy ai config`.
    pub command_prefix: Option<String>,
}

/// A node discovery came up with.
pub(crate) struct Found {
    pub(crate) id: String,
    pub(crate) node: AiNode,
    pub(crate) source: String,
}

impl From<DiscoveredNode> for Found {
    fn from(found: DiscoveredNode) -> Self {
        Found {
            id: found.suggested_id,
            node: found.node,
            source: found.description,
        }
    }
}

pub(crate) async fn discover_with<R: LineSource, W: Write>(
    config: &mut Config,
    opts: DiscoverOptions,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<Vec<String>> {
    // Naming a subscription or resource asks for Azure.
    let azure = opts.azure || opts.subscription.is_some() || opts.resource.is_some();
    let everywhere = !azure && !opts.local && !opts.env;

    let mut found = Vec::new();
    if opts.env || everywhere {
        found.extend(discover::discover_env_keys().into_iter().map(Found::from));
    }
    if opts.local || everywhere {
        found.extend(
            discover::discover_local()
                .await?
                .into_iter()
                .map(Found::from),
        );
        match discover::discover_ollama(None).await {
            Ok(models) => found.extend(models.into_iter().map(Found::from)),
            Err(_) => p.say("Ollama: not running on localhost:11434.")?,
        }
    }
    if azure || everywhere {
        let question = "Use the Azure CLI (az) to list your resources?";
        let allowed = azure_consent(config, question, p, store);
        let Some(allowed) = unless_cancelled(allowed, p)? else {
            return Ok(Vec::new());
        };
        if allowed {
            let kinds = [ProviderKind::MicrosoftFoundry, ProviderKind::AzureOpenAi];
            let listed = azure_deployments(
                &kinds,
                opts.subscription.as_deref(),
                opts.resource.as_deref(),
                p,
            )
            .await;
            match listed {
                Ok(deployments) => found.extend(deployments),
                Err(e) if e.is::<Cancelled>() => {
                    return unless_cancelled(Err(e), p).map(|found| found.unwrap_or_default());
                }
                // One failing source should not hide the others.
                Err(e) if everywhere => p.say(format_args!("Azure: {e:#}"))?,
                Err(e) => return Err(e),
            }
        } else if !p.is_interactive() {
            p.say(format_args!(
                "Azure: skipped. Run '{} discover --azure' in a terminal once to allow using the \
                 Azure CLI.",
                prefix(&opts.command_prefix)
            ))?;
        }
    }
    pick_and_add(config, found, opts.add_all, p, store)
}

/// Whether the Azure CLI may be used: as decided before, or asked now. A yes is remembered.
fn azure_consent<R: LineSource, W: Write>(
    config: &mut Config,
    question: &str,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<bool> {
    if config.consents.get(consent_keys::AZURE_CLI) == Some(&true) {
        return Ok(true);
    }
    if !p.is_interactive() || !p.confirm(question, true)? {
        return Ok(false);
    }
    remember_azure_consent(config, store)?;
    Ok(true)
}

fn remember_azure_consent(config: &mut Config, store: &mut dyn Store) -> Result<()> {
    let key = consent_keys::AZURE_CLI.to_string();
    if config.consents.insert(key, true) != Some(true) {
        store.save(config)?;
    }
    Ok(())
}

/// The deployments of the Azure subscription and resource the user picks (or named).
async fn azure_deployments<R: LineSource, W: Write>(
    kinds: &[ProviderKind],
    subscription: Option<&str>,
    resource: Option<&str>,
    p: &mut Prompter<R, W>,
) -> Result<Vec<Found>> {
    let mut subscription = subscription.map(str::to_string);
    if subscription.is_none() && p.is_interactive() {
        p.say("Listing your Azure subscriptions...")?;
        let all = azure_discover::list_subscriptions().await?;
        let picked = match all.as_slice() {
            [] => bail!("no enabled Azure subscriptions found, run 'az login' first"),
            [only] => only,
            _ => {
                let names: Vec<String> = all.iter().map(|s| s.to_string()).collect();
                let current = all.iter().position(|s| s.is_default);
                &all[p.choose("Subscription", &names, current)?]
            }
        };
        subscription = Some(picked.id.clone());
    }
    let subscription = subscription.as_deref();

    p.say("Listing your Azure AI resources...")?;
    let mut resources = Vec::new();
    for kind in kinds {
        let listed = match kind {
            ProviderKind::AzureOpenAi => {
                azure_discover::list_openai_resources_in(subscription).await?
            }
            _ => azure_discover::list_foundry_resources_in(subscription).await?,
        };
        resources.extend(listed.into_iter().map(|r| (kind, r)));
    }
    if let Some(name) = resource {
        let names: Vec<String> = resources.iter().map(|(_, r)| r.name.clone()).collect();
        resources.retain(|(_, r)| r.name.eq_ignore_ascii_case(name));
        if resources.is_empty() {
            bail!(
                "no Azure AI resource named '{name}' in the subscription. Found: {}",
                if names.is_empty() {
                    "none".to_string()
                } else {
                    join(&names)
                }
            );
        }
    }
    if resources.is_empty() {
        p.say("Azure: no such resources in the subscription.")?;
        return Ok(Vec::new());
    }
    if resources.len() > 1 && p.is_interactive() {
        let mut names: Vec<String> = resources
            .iter()
            .map(|(kind, r)| format!("{r}, {kind}"))
            .collect();
        names.push("all of them".to_string());
        let picked = p.choose("Resource", &names, None)?;
        if picked < resources.len() {
            resources = vec![resources.swap_remove(picked)];
        }
    }

    let list = |group: String, name: String| async move {
        azure_discover::list_deployments_in(subscription, &group, &name).await
    };
    deployments_on(&resources, list, p).await
}

/// The deployments on `resources`. One that cannot be listed is named and skipped, and only an
/// error when there is nothing else. `list` gets the resource group and the resource's name.
async fn deployments_on<F, Fut, R: LineSource, W: Write>(
    resources: &[(&ProviderKind, AzCognitiveAccount)],
    list: F,
    p: &mut Prompter<R, W>,
) -> Result<Vec<Found>>
where
    F: Fn(String, String) -> Fut,
    Fut: Future<Output = Result<Vec<AzDeployment>>> + Send,
{
    let mut found = Vec::new();
    let mut failed = 0;
    for (kind, resource) in resources {
        p.say(format_args!("Listing deployments on {}...", resource.name))?;
        let Some(group) = resource.resource_group.as_deref() else {
            p.say(format_args!(
                "  Skipped {}, it has no resource group.",
                resource.name
            ))?;
            continue;
        };
        let to_found = |deployment: AzDeployment| {
            let (id, node) = azure_discover::node_for_deployment(kind, resource, &deployment)?;
            let model = deployment.model_name();
            let source = if model == deployment.name {
                format!("on {}", resource.name)
            } else {
                format!("{model} on {}", resource.name)
            };
            Ok(Found { id, node, source })
        };
        let listed = list(group.to_string(), resource.name.clone())
            .await
            .and_then(|all| all.into_iter().map(to_found).collect::<Result<Vec<_>>>());
        match listed {
            Ok(listed) => found.extend(listed),
            Err(e) if resources.len() == 1 => return Err(e),
            Err(e) => {
                p.say(format_args!("  Skipped {}: {e:#}", resource.name))?;
                failed += 1;
            }
        }
    }
    if failed == resources.len() {
        bail!("could not list the deployments of any of the {failed} resources");
    }
    Ok(found)
}

/// Show what was found and add what the user picks. Existing nodes are never touched.
pub(crate) fn pick_and_add<R: LineSource, W: Write>(
    config: &mut Config,
    found: Vec<Found>,
    add_all: bool,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<Vec<String>> {
    if found.is_empty() {
        p.say("Nothing found.")?;
        return Ok(Vec::new());
    }
    p.say(format_args!("Found {}:", found.len()))?;
    let width = found.iter().map(|f| f.id.len()).max().unwrap_or_default();
    let lines: Vec<String> = found
        .iter()
        .map(|f| {
            let known = if config.nodes.contains_key(&f.id) {
                "  (already configured)"
            } else {
                ""
            };
            let caps = join(&f.node.capabilities);
            format!("{:<width$}  {caps:<9}  {}{known}", f.id, f.source)
        })
        .collect();
    p.numbered(&lines)?;

    let picked: Vec<usize> = if found.iter().all(|f| config.nodes.contains_key(&f.id)) {
        p.say("All of them are configured already.")?;
        return Ok(Vec::new());
    } else if add_all {
        (0..found.len()).collect()
    } else if p.is_interactive() {
        let answer = p.choose_many("Add which? (like 1,3 or all, Enter for none)", found.len());
        unless_cancelled(answer, p)?.unwrap_or_default()
    } else {
        p.say("Nothing added. Pass --add-all to add the new ones, or pick in a terminal.")?;
        return Ok(Vec::new());
    };

    let mut next = config.clone();
    let mut added = Vec::new();
    for (index, found) in found.into_iter().enumerate() {
        if !picked.contains(&index) || config.nodes.contains_key(&found.id) {
            continue;
        }
        if next.nodes.contains_key(&found.id) {
            p.say(format_args!(
                "  Skipped {} from {}: another one with that name was just added.",
                found.id, found.source
            ))?;
            continue;
        }
        let defaults = node_actions::upsert_node(&mut next, found.id.clone(), found.node);
        added.push((found.id, defaults));
    }
    if added.is_empty() {
        return Ok(Vec::new());
    }
    store.save(&next)?;
    *config = next;
    for (id, defaults) in &added {
        p.say(done(format_args!("Added {id}")))?;
        say_defaults(defaults, id, p)?;
    }
    say_local_config(p, store)?;
    Ok(added.into_iter().map(|(id, _)| id).collect())
}

/// Offer to look the connection up instead of typing it, and fill in the draft from the pick.
/// Returns whether that settled the connection.
async fn offer_discovery<R: LineSource, W: Write>(
    config: &mut Config,
    draft: &mut NodeDraft,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<bool> {
    let found = match draft.provider {
        ProviderKind::AzureOpenAi | ProviderKind::MicrosoftFoundry
            if draft.get(Field::Endpoint).is_none() =>
        {
            // This yes is also the consent to run the Azure CLI.
            if !p.confirm("Find your deployments with the Azure CLI?", true)? {
                return Ok(false);
            }
            remember_azure_consent(config, store)?;
            azure_deployments(std::slice::from_ref(&draft.provider), None, None, p).await
        }
        ProviderKind::Ollama => {
            if !p.confirm("List the models Ollama has?", true)? {
                return Ok(false);
            }
            discover::discover_ollama(draft.get(Field::Endpoint))
                .await
                .map(|models| models.into_iter().map(Found::from).collect())
        }
        _ => return Ok(false),
    };
    let mut found: Vec<Found> = match found {
        Ok(found) if found.is_empty() => {
            p.say("Found none, so let's fill it in by hand.")?;
            return Ok(false);
        }
        Ok(found) => found,
        Err(e) if e.is::<Cancelled>() => return Err(e),
        Err(e) => {
            p.say(format_args!("That did not work: {e:#}"))?;
            p.say("Let's fill it in by hand.")?;
            return Ok(false);
        }
    };
    let mut names: Vec<String> = found
        .iter()
        .map(|f| format!("{} ({})", f.id, join(&f.node.capabilities)))
        .collect();
    names.push("none of these, fill it in by hand".to_string());
    let picked = p.choose("Which one", &names, None)?;
    if picked == found.len() {
        return Ok(false);
    }
    use_found(draft, &found.swap_remove(picked).node);
    Ok(true)
}

/// Take over the connection of a discovered node, and its capabilities unless already given.
fn use_found(draft: &mut NodeDraft, node: &AiNode) {
    let pick = NodeDraft::from_node(node);
    for rule in field_rules(&draft.provider) {
        // Not every field comes with the pick, like an API version given as a flag.
        if let Some(value) = pick.get(rule.field) {
            draft.set(rule.field, Some(value.to_string()));
        }
    }
    if draft.capabilities.is_empty() {
        draft.capabilities = pick.capabilities;
    }
}

// ---------------------------------------------------------------------------
// Menu and connectivity test
// ---------------------------------------------------------------------------

/// The numbered menu behind a bare `ai config`, until the user quits.
pub(crate) async fn menu_with<R: LineSource, W: Write>(
    config: &mut Config,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<()> {
    const QUIT: usize = 6;
    let items = [
        "Add a node",
        "Edit a node",
        "Remove a node",
        "Set a default",
        "Discover nodes",
        "Test a node",
        "Quit",
    ]
    .map(str::to_string);

    let mut shown = None;
    loop {
        // Show the nodes at the start and whenever they changed.
        let state = (config.nodes.clone(), config.defaults.clone());
        if shown.as_ref() != Some(&state) {
            p.say("")?;
            if config.nodes.is_empty() {
                p.say("No nodes configured yet. A node is a model from one provider.")?;
                p.say("")?;
            } else {
                p.say(nodes_table(config).trim_end())?;
                p.say("")?;
            }
            shown = Some(state);
        }
        let picked = match p.choose("What next?", &items, Some(QUIT)) {
            Ok(QUIT) => return Ok(()),
            Ok(picked) => picked,
            Err(e) if e.is::<Cancelled>() => return Ok(()),
            Err(e) => return Err(e),
        };
        p.say("")?;
        match menu_action(picked, config, p, store).await {
            Ok(()) => {}
            Err(e) if e.is::<Cancelled>() => p.say("Cancelled, nothing saved.")?,
            Err(e) => p.say(format_args!("{} {e:#}", "✗".red().bold()))?,
        }
        p.say("")?;
    }
}

async fn menu_action<R: LineSource, W: Write>(
    picked: usize,
    config: &mut Config,
    p: &mut Prompter<R, W>,
    store: &mut dyn Store,
) -> Result<()> {
    match picked {
        0 => {
            add_node_with(config, AddNodeOptions::default(), p, store).await?;
        }
        4 => {
            discover_with(config, DiscoverOptions::default(), p, store).await?;
        }
        _ if config.nodes.is_empty() => p.say("Add a node first.")?,
        1 => {
            let id = choose_node(config, None, p)?;
            edit_node_with(config, &id, EditNodeOptions::default(), p, store).await?;
        }
        2 => {
            let id = choose_node(config, None, p)?;
            remove_node_with(config, &id, false, DEFAULT_PREFIX, p, store)?;
        }
        3 => {
            let caps: Vec<String> = ALL_CAPABILITY_KEYS
                .iter()
                .filter(|key| config.nodes.values().any(|n| has(n, key)))
                .map(|key| key.to_string())
                .collect();
            let cap = &caps[p.choose("Default for", &caps, None)?];
            let id = choose_node(config, Some(cap), p)?;
            set_default_with(config, cap, &id, DEFAULT_PREFIX, p, store)?;
        }
        _ => {
            let id = choose_node(config, None, p)?;
            p.say(format_args!("Testing {id}..."))?;
            let reply = test_node(&id, &config.nodes[&id]).await?;
            p.say(done(format_args!("{reply}")))?;
        }
    }
    Ok(())
}

fn has(node: &AiNode, capability_key: &str) -> bool {
    node.capabilities
        .iter()
        .any(|c| c.config_key() == capability_key)
}

/// Pick one of the nodes, only those with `capability` when given.
fn choose_node<R: LineSource, W: Write>(
    config: &Config,
    capability: Option<&str>,
    p: &mut Prompter<R, W>,
) -> Result<String> {
    let ids: Vec<String> = config
        .nodes
        .iter()
        .filter(|(_, node)| capability.is_none_or(|key| has(node, key)))
        .map(|(id, _)| id.clone())
        .collect();
    Ok(ids[p.choose("Node", &ids, None)?].clone())
}

/// Send one small request to a node and tell what came back.
async fn test_node(id: &str, node: &AiNode) -> Result<String> {
    const TIMEOUT: Duration = Duration::from_secs(30);
    let client = Client::for_config_node(id, node)?;
    let request = async {
        if node.has_capability(&Capability::Chat) {
            let messages = [Message::user("Say hello in one sentence.")];
            Ok(client.chat(&messages).await?.content)
        } else if node.has_capability(&Capability::Embedding) {
            client.embed_one("ping").await?;
            Ok("Embedding works".to_string())
        } else if node.has_capability(&Capability::Eval) {
            let question = Question::yes_no("Does the text mention a color?");
            client.eval_one("The sky is blue.", question).await?;
            Ok("Eval works".to_string())
        } else {
            Ok(format!(
                "Not tested, since generating {} costs money. Try: ailloy {} --node {id}",
                join(&node.capabilities),
                node.capabilities.first().unwrap_or(&Capability::Image)
            ))
        }
    };
    tokio::time::timeout(TIMEOUT, request)
        .await
        .map_err(|_| anyhow!("{id} did not answer within {} seconds", TIMEOUT.as_secs()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Keeps saves and secrets in memory.
    #[derive(Default)]
    struct MemoryStore {
        saved: Option<Config>,
        keys: BTreeMap<String, String>,
        /// Saving the config fails, like on a full disk.
        full_disk: bool,
        /// The keychain cannot be read.
        locked: bool,
        local: Option<PathBuf>,
    }

    impl Store for MemoryStore {
        fn save(&mut self, config: &Config) -> Result<()> {
            if self.full_disk {
                bail!("disk full");
            }
            self.saved = Some(config.clone());
            Ok(())
        }
        fn key(&mut self, node_id: &str) -> Result<Option<String>> {
            if self.locked {
                bail!("keychain locked");
            }
            Ok(self.keys.get(node_id).cloned())
        }
        fn set_key(&mut self, node_id: &str, key: &str) -> Result<()> {
            self.keys.insert(node_id.into(), key.into());
            Ok(())
        }
        fn delete_key(&mut self, node_id: &str) {
            self.keys.remove(node_id);
        }
        fn local_config(&self) -> Option<PathBuf> {
            self.local.clone()
        }
    }

    fn add_options(provider: ProviderKind, model: &str) -> AddNodeOptions {
        AddNodeOptions {
            provider: Some(provider),
            model: Some(model.into()),
            ..Default::default()
        }
    }

    /// `openai/gpt-x`, alias `fast`, default for chat, with a default parameter.
    fn config_with_openai() -> Config {
        let mut node = AiNode::new(ProviderKind::OpenAi);
        node.model = Some("gpt-x".into());
        node.alias = Some("fast".into());
        node.auth = Some(Auth::Env("OPENAI_API_KEY".into()));
        node.capabilities = vec![Capability::Chat];
        node.node_defaults = Some([("chat.temperature".into(), "0.2".into())].into());
        let mut config = Config::default();
        config.nodes.insert("openai/gpt-x".into(), node);
        config.defaults.insert("chat".into(), "openai/gpt-x".into());
        config
    }

    /// `config_with_openai`, with the node's key in the keychain.
    fn with_stored_key() -> (Config, MemoryStore) {
        let mut config = config_with_openai();
        let node = config.nodes.get_mut("openai/gpt-x").unwrap();
        node.auth = Some(Auth::Keychain(true));
        let mut store = MemoryStore::default();
        store.keys.insert("openai/gpt-x".into(), "sk-old".into());
        (config, store)
    }

    #[tokio::test]
    async fn a_failed_save_puts_the_old_key_back() {
        let (mut config, mut store) = with_stored_key();
        store.full_disk = true;
        let opts = EditNodeOptions {
            key: Some("sk-new".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let err = edit_node_with(&mut config, "fast", opts, &mut p, &mut store)
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("disk full"));
        assert_eq!(store.keys["openai/gpt-x"], "sk-old");

        // Renaming: the old key stays, no new one is left behind.
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            ..Default::default()
        };
        edit_node_with(&mut config, "fast", opts, &mut p, &mut store)
            .await
            .unwrap_err();
        assert_eq!(
            store.keys,
            [("openai/gpt-x".to_string(), "sk-old".to_string())].into()
        );
    }

    #[tokio::test]
    async fn a_failed_save_leaves_no_key_for_a_node_that_was_not_added() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        store.full_disk = true;
        let opts = AddNodeOptions {
            auth: Some(AuthChoice::Keychain),
            key: Some("sk-new".into()),
            ..add_options(ProviderKind::OpenAi, "gpt-x")
        };
        let mut p = Prompter::non_interactive();
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap_err();
        assert!(store.keys.is_empty());
    }

    #[tokio::test]
    async fn renaming_stops_when_the_keychain_cannot_be_read() {
        let (mut config, mut store) = with_stored_key();
        store.locked = true;
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit_node_with(&mut config, "fast", opts, &mut p, &mut store)
            .await
            .unwrap_err();
        assert!(config.nodes.contains_key("openai/gpt-x"));
        assert!(store.saved.is_none());
    }

    #[cfg(feature = "keychain")]
    #[test]
    fn only_a_missing_entry_counts_as_no_key() {
        let missing = Err(anyhow::Error::from(keyring::Error::NoEntry).context("no secret"));
        assert_eq!(stored_key("x", missing).unwrap(), None);
        let denied = keyring::Error::NoStorageAccess("denied".into());
        let err = stored_key("x", Err(anyhow::Error::from(denied).context("no secret")));
        assert!(err.unwrap_err().to_string().contains("nlock the keychain"));
    }

    #[tokio::test]
    async fn add_force_can_be_run_again_with_the_same_alias() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = AddNodeOptions {
            alias: Some("fast".into()),
            force: true,
            ..add_options(ProviderKind::OpenAi, "gpt-x")
        };
        let mut p = Prompter::non_interactive();
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        assert_eq!(config.nodes["openai/gpt-x"].alias.as_deref(), Some("fast"));
        // Another node still cannot take it.
        let opts = AddNodeOptions {
            alias: Some("fast".into()),
            ..add_options(ProviderKind::OpenAi, "gpt-y")
        };
        let err = add_node_with(&mut config, opts, &mut p, &mut store).await;
        assert!(err.unwrap_err().to_string().contains("already refers to"));
    }

    #[tokio::test]
    async fn replacing_a_node_guided_keeps_its_alias_on_enter() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        // Provider, model, endpoint, replace, then Enter for the rest.
        let mut p = Prompter::scripted("openai\ngpt-x\n\ny\n\n\n\n\n\n");
        let added = add_node_with(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap();
        assert!(added.is_some(), "{}", p.output());
        let alias = config.nodes["openai/gpt-x"].alias.as_deref();
        assert_eq!(alias, Some("fast"), "{}", p.output());
    }

    #[tokio::test]
    async fn losing_a_capability_clears_its_default_and_fallback() {
        let mut config = config_with_openai();
        let node = config.nodes.get_mut("openai/gpt-x").unwrap();
        node.capabilities.push(Capability::Image);
        config
            .defaults
            .insert("image".into(), "openai/gpt-x".into());
        config
            .fallbacks
            .insert("image".into(), vec!["openai/gpt-x".into()]);

        let (mut added, mut store) = (config.clone(), MemoryStore::default());
        let opts = AddNodeOptions {
            capabilities: vec![Capability::Chat],
            force: true,
            ..add_options(ProviderKind::OpenAi, "gpt-x")
        };
        let mut p = Prompter::non_interactive();
        add_node_with(&mut added, opts, &mut p, &mut store)
            .await
            .unwrap();
        let opts = EditNodeOptions {
            capabilities: vec![Capability::Chat],
            ..Default::default()
        };
        edit_node_with(&mut config, "fast", opts, &mut p, &mut store)
            .await
            .unwrap();
        for config in [added, config] {
            assert_eq!(config.defaults.keys().collect::<Vec<_>>(), ["chat"]);
            assert!(config.fallbacks.is_empty());
        }
        let out = p.output();
        assert_eq!(out.matches("No longer used as").count(), 2, "{out}");
    }

    #[tokio::test]
    async fn a_local_config_is_pointed_out() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        store.local = Some("/work/.ailloy.yaml".into());
        let mut p = Prompter::non_interactive();
        let opts = add_options(ProviderKind::Anthropic, "claude-x");
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        set_default_with(
            &mut config,
            "chat",
            "fast",
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap();
        remove_node_with(
            &mut config,
            "fast",
            true,
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap();
        let out = p.output();
        assert_eq!(out.matches("/work/.ailloy.yaml").count(), 3, "{out}");
        assert!(!out.contains("Test it"), "{out}");

        let opts = EditNodeOptions {
            alias: Some("a".into()),
            ..Default::default()
        };
        let err = edit_node_with(&mut config, "loc", opts, &mut p, &mut store).await;
        let err = err.unwrap_err().to_string();
        assert!(err.contains("/work/.ailloy.yaml"), "{err}");
    }

    #[tokio::test]
    async fn a_key_without_an_auth_method_is_refused() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        config.nodes.get_mut("openai/gpt-x").unwrap().auth = None;
        let opts = EditNodeOptions {
            key: Some("sk-1".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let err = edit_node_with(&mut config, "fast", opts, &mut p, &mut store).await;
        assert!(err.unwrap_err().to_string().contains("--auth keychain"));

        let opts = AddNodeOptions {
            key: Some("sk-1".into()),
            ..add_options(ProviderKind::Ollama, "llama3")
        };
        let err = add_node_with(&mut config, opts, &mut p, &mut store).await;
        assert!(err.unwrap_err().to_string().contains("no API key"));
    }

    fn unchanged(config: &Config, store: &MemoryStore) {
        let before = config_with_openai();
        assert_eq!(config.nodes, before.nodes);
        assert_eq!(config.defaults, before.defaults);
        assert!(store.saved.is_none());
    }

    // --- add --------------------------------------------------------------

    #[tokio::test]
    async fn add_from_flags_needs_no_terminal() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        let id = add_node_with(
            &mut config,
            add_options(ProviderKind::OpenAi, "gpt-x"),
            &mut p,
            &mut store,
        )
        .await
        .unwrap();
        assert_eq!(id.as_deref(), Some("openai/gpt-x"));
        assert_eq!(config.defaults["chat"], "openai/gpt-x");
        assert_eq!(store.saved.unwrap().nodes, config.nodes);
        let out = p.output();
        assert!(out.contains("Added openai/gpt-x"), "{out}");
        assert!(out.contains("Default for chat"), "{out}");
        assert!(out.contains("ailloy ai test"), "{out}");
    }

    #[tokio::test]
    async fn add_with_everything_required_asks_nothing_on_a_terminal() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        // No scripted answers: any question would cancel.
        let mut p = Prompter::scripted("");
        let opts = AddNodeOptions {
            provider: Some(ProviderKind::AzureOpenAi),
            endpoint: Some("https://mklab.openai.azure.com".into()),
            deployment: Some("gpt-6.1-terra".into()),
            auth: Some(AuthChoice::AzureCli),
            alias: Some("terra".into()),
            default_for: vec![Capability::Chat],
            ..Default::default()
        };
        let id = add_node_with(&mut config, opts, &mut p, &mut store).await;
        assert_eq!(id.unwrap().as_deref(), Some("azure-openai/gpt-6.1-terra"));
    }

    #[tokio::test]
    async fn add_without_a_terminal_lists_every_missing_flag() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let opts = AddNodeOptions {
            provider: Some(ProviderKind::AzureOpenAi),
            auth: Some(AuthChoice::Keychain),
            command_prefix: Some("pidge ai config".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let err = add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        for needle in [
            "--endpoint",
            "--deployment",
            "--key-stdin",
            "pidge ai config add azure-openai",
        ] {
            assert!(err.contains(needle), "{needle} not in: {err}");
        }
        let err = add_node_with(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("provider"), "{err}");
        assert!(config.nodes.is_empty());
    }

    #[tokio::test]
    async fn add_guided_azure_matches_the_spec() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        // Provider, discovery offer, endpoint, deployment, API version, auth, capabilities, alias.
        let mut p = Prompter::scripted(
            "3\nn\nhttps://mklab.openai.azure.com\ngpt-6.1-terra\n\n\n\nterra\n",
        );
        let id = add_node_with(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(id, "azure-openai/gpt-6.1-terra");
        let node = &config.nodes[&id];
        assert_eq!(node.auth, Some(Auth::AzureCli(true)));
        assert_eq!(node.alias.as_deref(), Some("terra"));
        assert_eq!(node.capabilities, [Capability::Chat]);
        assert_eq!(node.api_version, None);
    }

    #[tokio::test]
    async fn add_guided_skips_what_was_given() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let opts = AddNodeOptions {
            provider: Some(ProviderKind::Anthropic),
            alias: Some("c".into()),
            ..Default::default()
        };
        // Model, auth, capabilities.
        let mut p = Prompter::scripted("claude-x\n\n\n");
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        let out = p.output();
        assert!(!out.contains("Provider:"), "{out}");
        assert!(!out.contains("Alias"), "{out}");
        assert_eq!(
            config.nodes["anthropic/claude-x"].alias.as_deref(),
            Some("c")
        );
    }

    #[tokio::test]
    async fn add_guided_asks_again_for_a_capability_the_provider_lacks() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let mut p = Prompter::scripted("openai\ngpt-x\n\n\nvideo\nchat, image\n\n");
        add_node_with(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap();
        assert!(p.output().contains("openai nodes can do: chat, image"));
        assert_eq!(
            config.nodes["openai/gpt-x"].capabilities,
            [Capability::Chat, Capability::Image]
        );
    }

    #[tokio::test]
    async fn add_cancelled_midway_saves_nothing() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let mut p = Prompter::scripted("2\nclaude-x\n");
        let id = add_node_with(&mut config, Default::default(), &mut p, &mut store).await;
        assert_eq!(id.unwrap(), None);
        assert!(config.nodes.is_empty());
        assert!(store.saved.is_none());
        assert!(p.output().contains("nothing saved"));
    }

    #[tokio::test]
    async fn add_existing_node_needs_force() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        let mut opts = add_options(ProviderKind::OpenAi, "gpt-x");
        opts.endpoint = Some("https://proxy".into());
        let err = add_node_with(&mut config, opts.clone(), &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("edit openai/gpt-x"), "{err}");
        assert!(err.contains("--force"), "{err}");
        unchanged(&config, &store);

        opts.force = true;
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        let node = &config.nodes["openai/gpt-x"];
        assert_eq!(node.endpoint.as_deref(), Some("https://proxy"));
        assert_eq!(config.defaults["chat"], "openai/gpt-x");
    }

    #[tokio::test]
    async fn add_with_a_bad_parameter_changes_nothing() {
        for (key, value) in [("image.nope", "x"), ("chat.temperature", "hot")] {
            let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
            let mut opts = add_options(ProviderKind::OpenAi, "gpt-y");
            opts.auth = Some(AuthChoice::Keychain);
            opts.key = Some("sk-1".into());
            opts.node_defaults = vec![(key.into(), value.into())];
            let mut p = Prompter::non_interactive();
            let err = add_node_with(&mut config, opts, &mut p, &mut store)
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains(key), "{err}");
            unchanged(&config, &store);
            assert!(store.keys.is_empty());
        }
    }

    #[tokio::test]
    async fn add_refuses_an_alias_in_use() {
        for alias in ["fast", "openai/gpt-x"] {
            let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
            let mut opts = add_options(ProviderKind::OpenAi, "gpt-y");
            opts.alias = Some(alias.into());
            let mut p = Prompter::non_interactive();
            let err = add_node_with(&mut config, opts, &mut p, &mut store)
                .await
                .unwrap_err()
                .to_string();
            assert!(err.contains("openai/gpt-x"), "{err}");
            unchanged(&config, &store);
        }
    }

    #[tokio::test]
    async fn add_puts_a_keychain_key_in_the_keychain_only() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let mut opts = add_options(ProviderKind::OpenAi, "gpt-x");
        opts.auth = Some(AuthChoice::Keychain);
        // The one thing missing is the key, so it is the one thing asked for.
        let mut p = Prompter::scripted("sk-secret\n");
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        assert_eq!(store.keys["openai/gpt-x"], "sk-secret");
        assert_eq!(
            config.nodes["openai/gpt-x"].auth,
            Some(Auth::Keychain(true))
        );
    }

    #[tokio::test]
    async fn add_guided_asks_for_the_key_right_after_the_method() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        // Provider, model, keychain, key, alias.
        let mut p = Prompter::scripted("anthropic\nclaude-x\n2\nsk-1\nc\n");
        add_node_with(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap();
        assert_eq!(store.keys["anthropic/claude-x"], "sk-1");
        assert_eq!(
            config.nodes["anthropic/claude-x"].alias.as_deref(),
            Some("c")
        );
    }

    #[tokio::test]
    async fn add_default_for_a_missing_capability_is_an_error() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let mut opts = add_options(ProviderKind::OpenAi, "gpt-y");
        opts.default_for = vec![Capability::Image];
        let mut p = Prompter::non_interactive();
        let result = add_node_with(&mut config, opts, &mut p, &mut store).await;
        assert!(result.unwrap_err().to_string().contains("image"));
        unchanged(&config, &store);
    }

    #[tokio::test]
    async fn add_guided_offers_to_take_over_an_existing_default() {
        for (answer, expected) in [("y", "anthropic/claude-x"), ("", "openai/gpt-x")] {
            let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
            let mut p = Prompter::scripted(&format!("anthropic\nclaude-x\n\n\n{answer}\n"));
            add_node_with(&mut config, Default::default(), &mut p, &mut store)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(config.defaults["chat"], expected);
        }
    }

    // --- edit -------------------------------------------------------------

    async fn edit(
        config: &mut Config,
        opts: EditNodeOptions,
        p: &mut Prompter<std::io::Cursor<String>, Vec<u8>>,
        store: &mut MemoryStore,
    ) -> Result<Option<String>> {
        edit_node_with(config, "fast", opts, p, store).await
    }

    #[tokio::test]
    async fn edit_changes_only_what_was_given() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            endpoint: Some("https://proxy".into()),
            node_defaults: vec![("chat.max_tokens".into(), "100".into())],
            ..Default::default()
        };
        let id = edit(
            &mut config,
            opts,
            &mut Prompter::non_interactive(),
            &mut store,
        )
        .await
        .unwrap();
        assert_eq!(id.as_deref(), Some("openai/gpt-x"));
        let mut expected = config_with_openai().nodes["openai/gpt-x"].clone();
        expected.endpoint = Some("https://proxy".into());
        expected
            .node_defaults
            .as_mut()
            .unwrap()
            .insert("chat.max_tokens".into(), "100".into());
        assert_eq!(config.nodes["openai/gpt-x"], expected);
        assert!(store.saved.is_some());
    }

    #[tokio::test]
    async fn edit_can_unset_parameters_and_the_alias() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            unset_node_defaults: vec!["chat.temperature".into()],
            clear_alias: true,
            ..Default::default()
        };
        edit(
            &mut config,
            opts,
            &mut Prompter::non_interactive(),
            &mut store,
        )
        .await
        .unwrap();
        let node = &config.nodes["openai/gpt-x"];
        assert_eq!(node.node_defaults, None);
        assert_eq!(node.alias, None);
    }

    #[tokio::test]
    async fn edit_unsetting_a_parameter_that_is_not_set_is_an_error() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            unset_node_defaults: vec!["chat.temprature".into()],
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let err = edit(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("chat.temprature"), "{err}");
        unchanged(&config, &store);
    }

    #[tokio::test]
    async fn edit_model_renames_and_carries_defaults_and_key() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        config.nodes.get_mut("openai/gpt-x").unwrap().auth = Some(Auth::Keychain(true));
        store.keys.insert("openai/gpt-x".into(), "sk-1".into());
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let id = edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        assert_eq!(id.as_deref(), Some("openai/gpt-y"));
        assert!(!config.nodes.contains_key("openai/gpt-x"));
        assert_eq!(config.defaults["chat"], "openai/gpt-y");
        assert_eq!(
            store.keys,
            [("openai/gpt-y".to_string(), "sk-1".to_string())].into()
        );
        assert!(p.output().contains("Renamed openai/gpt-x to openai/gpt-y"));
    }

    #[tokio::test]
    async fn edit_rename_without_a_stored_key_succeeds_and_says_so() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        config.nodes.get_mut("openai/gpt-x").unwrap().auth = Some(Auth::Keychain(true));
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        assert!(p.output().contains("set-key openai/gpt-y"));
    }

    #[tokio::test]
    async fn edit_keeps_an_id_that_was_not_derived_from_the_model() {
        let mut config = Config::default();
        let node = config_with_openai().nodes["openai/gpt-x"].clone();
        config.nodes.insert("my-tool-node".into(), node);
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let id = edit(&mut config, opts, &mut p, &mut MemoryStore::default())
            .await
            .unwrap();
        assert_eq!(id.as_deref(), Some("my-tool-node"));
    }

    #[tokio::test]
    async fn edit_with_one_bad_value_changes_nothing() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            endpoint: Some("https://proxy".into()),
            node_defaults: vec![("chat.temperature".into(), "hot".into())],
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        assert!(edit(&mut config, opts, &mut p, &mut store).await.is_err());
        unchanged(&config, &store);
    }

    #[tokio::test]
    async fn edit_guided_enter_keeps_everything() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        // Model, endpoint, auth, capabilities, alias.
        let mut p = Prompter::scripted("\n\n\n\n\n");
        let id = edit(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap();
        assert_eq!(id.as_deref(), Some("openai/gpt-x"));
        assert_eq!(config.nodes, config_with_openai().nodes);
        assert!(p.output().contains("Model (gpt-x): "), "{}", p.output());
    }

    #[tokio::test]
    async fn edit_without_changes_or_terminal_is_an_error() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        let err = edit(&mut config, Default::default(), &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("ailloy ai config edit --help"), "{err}");
    }

    #[tokio::test]
    async fn edit_to_keychain_moves_the_key_out_of_the_config() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        config.nodes.get_mut("openai/gpt-x").unwrap().auth = Some(Auth::ApiKey("sk-1".into()));
        let opts = EditNodeOptions {
            auth: Some(AuthChoice::Keychain),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        assert_eq!(store.keys["openai/gpt-x"], "sk-1");
        assert_eq!(
            config.nodes["openai/gpt-x"].auth,
            Some(Auth::Keychain(true))
        );
    }

    #[tokio::test]
    async fn edit_dropping_a_capability_drops_its_default() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            capabilities: vec![Capability::Image],
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        assert!(!config.defaults.contains_key("chat"));
        assert!(p.output().contains("default for chat"), "{}", p.output());
    }

    #[tokio::test]
    async fn edit_unknown_node_points_to_list() {
        let mut p = Prompter::non_interactive();
        let err = edit(
            &mut Config::default(),
            Default::default(),
            &mut p,
            &mut MemoryStore::default(),
        )
        .await
        .unwrap_err()
        .to_string();
        assert!(err.contains("ailloy ai config list"), "{err}");
    }

    // --- leftover keychain keys ---------------------------------------------

    #[tokio::test]
    async fn leaving_the_keychain_says_the_key_is_still_there() {
        let (mut config, mut store) = with_stored_key();
        let opts = EditNodeOptions {
            model: Some("gpt-y".into()),
            auth: Some(AuthChoice::Env),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        let said = p.output();
        assert!(
            said.contains("still in the OS keychain") && said.contains("account 'openai/gpt-x'"),
            "{said}"
        );

        let (mut config, mut store) = with_stored_key();
        let opts = AddNodeOptions {
            force: true,
            auth: Some(AuthChoice::Env),
            ..add_options(ProviderKind::OpenAi, "gpt-x")
        };
        let mut p = Prompter::non_interactive();
        add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap();
        assert!(
            p.output().contains("still in the OS keychain"),
            "{}",
            p.output()
        );
    }

    #[tokio::test]
    async fn going_back_to_the_keychain_says_which_key_is_used() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        store.keys.insert("openai/gpt-x".into(), "sk-old".into());
        let opts = EditNodeOptions {
            auth: Some(AuthChoice::Keychain),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        let said = p.output();
        assert!(said.contains("Uses the API key that was already"), "{said}");
        assert!(said.contains("set-key openai/gpt-x"), "{said}");

        // Nothing to say about a key that was just given.
        let (mut config, mut store) = with_stored_key();
        let opts = EditNodeOptions {
            key: Some("sk-new".into()),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
        assert!(!p.output().contains("API key"), "{}", p.output());
    }

    // --- agents at a path of their own --------------------------------------

    fn config_with_agent(binary: &str) -> Config {
        let mut node = AiNode::new(ProviderKind::LocalAgent);
        node.binary = Some(binary.into());
        node.alias = Some("fast".into());
        node.capabilities = vec![Capability::Chat];
        let mut config = Config::default();
        config.nodes.insert("local-agent/mine".into(), node);
        config
    }

    #[tokio::test]
    async fn a_node_with_its_own_agent_path_can_be_edited() {
        for binary in ["/opt/claude", "/opt/some-agent"] {
            let mut config = config_with_agent(binary);
            let opts = EditNodeOptions {
                alias: Some("local".into()),
                ..Default::default()
            };
            let mut p = Prompter::non_interactive();
            edit(&mut config, opts, &mut p, &mut MemoryStore::default())
                .await
                .unwrap();
            let node = &config.nodes["local-agent/mine"];
            assert_eq!(node.alias.as_deref(), Some("local"));
            assert_eq!(node.binary.as_deref(), Some(binary));

            // Guided, Enter keeps the path too.
            let mut p = Prompter::scripted("\n\n\n\n");
            edit_node_with(
                &mut config,
                "local",
                EditNodeOptions::default(),
                &mut p,
                &mut MemoryStore::default(),
            )
            .await
            .unwrap()
            .expect("not cancelled");
            let node = &config.nodes["local-agent/mine"];
            assert_eq!(node.binary.as_deref(), Some(binary), "{}", p.output());
        }
    }

    // --- parameters that fit the node ---------------------------------------

    #[tokio::test]
    async fn a_parameter_the_node_cannot_use_is_refused() {
        let image = || vec![("image.quality".to_string(), "high".to_string())];
        // Not one of its capabilities.
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let opts = EditNodeOptions {
            node_defaults: image(),
            ..Default::default()
        };
        let mut p = Prompter::non_interactive();
        let err = edit(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("image.quality") && err.contains("--capability"),
            "{err}"
        );
        assert!(err.contains("chat.temperature"), "{err}");
        unchanged(&config, &store);

        // Nothing the provider has.
        let mut opts = add_options(ProviderKind::Anthropic, "claude-x");
        opts.node_defaults = image();
        let err = add_node_with(&mut config, opts, &mut p, &mut store)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("anthropic nodes have no 'image.quality'"),
            "{err}"
        );
        unchanged(&config, &store);

        // Fine together with the capability it needs.
        let opts = EditNodeOptions {
            node_defaults: image(),
            capabilities: vec![Capability::Chat, Capability::Image],
            ..Default::default()
        };
        edit(&mut config, opts, &mut p, &mut store).await.unwrap();
    }

    // --- remove and default -------------------------------------------------

    #[test]
    fn remove_without_a_terminal_needs_yes() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        let err = remove_node_with(
            &mut config,
            "fast",
            false,
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--yes"), "{err}");
        unchanged(&config, &store);
        assert!(
            remove_node_with(
                &mut config,
                "fast",
                true,
                DEFAULT_PREFIX,
                &mut p,
                &mut store
            )
            .unwrap()
        );
        assert!(config.nodes.is_empty());
        assert!(p.output().contains("default for chat"), "{}", p.output());
    }

    #[test]
    fn remove_asks_first_and_no_is_the_default() {
        for answer in ["n\n", "\n", ""] {
            let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
            let mut p = Prompter::scripted(answer);
            assert!(
                !remove_node_with(
                    &mut config,
                    "fast",
                    false,
                    DEFAULT_PREFIX,
                    &mut p,
                    &mut store
                )
                .unwrap()
            );
            unchanged(&config, &store);
        }
    }

    #[test]
    fn set_default_resolves_aliases_and_checks_the_capability() {
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        config.defaults.clear();
        let mut p = Prompter::non_interactive();
        let id = set_default_with(
            &mut config,
            "chat",
            "fast",
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap();
        assert_eq!(id, "openai/gpt-x");
        assert_eq!(config.defaults["chat"], "openai/gpt-x");
        let err = set_default_with(
            &mut config,
            "image",
            "fast",
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("--capability image"), "{err}");
        let err = set_default_with(
            &mut config,
            "video",
            "fast",
            DEFAULT_PREFIX,
            &mut p,
            &mut store,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("openai nodes cannot do video"), "{err}");
    }

    #[test]
    fn remove_and_set_default_name_the_callers_command() {
        const PREFIX: &str = "pidge ai config";
        let (mut config, mut store) = (config_with_openai(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        let errors = [
            remove_node_with(&mut config, "nope", true, PREFIX, &mut p, &mut store).unwrap_err(),
            set_default_with(&mut config, "chat", "nope", PREFIX, &mut p, &mut store).unwrap_err(),
            set_default_with(&mut config, "image", "fast", PREFIX, &mut p, &mut store).unwrap_err(),
        ];
        for err in errors.map(|e| e.to_string()) {
            assert!(
                err.contains(PREFIX) && !err.contains(DEFAULT_PREFIX),
                "{err}"
            );
        }
        assert!(remove_node_with(&mut config, "fast", true, PREFIX, &mut p, &mut store).unwrap());
        let said = p.output();
        assert!(
            said.contains(PREFIX) && !said.contains(DEFAULT_PREFIX),
            "{said}"
        );
    }

    // --- discover -----------------------------------------------------------

    fn resource(name: &str) -> AzCognitiveAccount {
        serde_json::from_value(serde_json::json!({
            "name": name, "resourceGroup": "rg",
            "properties": {"endpoint": format!("https://{name}.cognitiveservices.azure.com/")}
        }))
        .unwrap()
    }

    /// Lists one deployment, named after the resource, except on resources called `broken`.
    async fn list_unless_broken(_group: String, name: String) -> Result<Vec<AzDeployment>> {
        if name.starts_with("broken") {
            bail!("no access to {name}");
        }
        let deployment = serde_json::json!([{"name": format!("gpt-{name}"), "properties": null}]);
        Ok(serde_json::from_value(deployment)?)
    }

    #[tokio::test]
    async fn one_failing_azure_resource_does_not_hide_the_others() {
        let kind = ProviderKind::MicrosoftFoundry;
        let mut p = Prompter::non_interactive();
        let resources = [(&kind, resource("broken")), (&kind, resource("good"))];
        let found = deployments_on(&resources, list_unless_broken, &mut p)
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "microsoft-foundry/gpt-good");
        assert!(p.output().contains("no access to broken"), "{}", p.output());

        // But when none of them works, that is an error.
        let failing = [(&kind, resource("broken")), (&kind, resource("broken2"))];
        for resources in [&failing[..1], &failing[..]] {
            let err = deployments_on(resources, list_unless_broken, &mut p).await;
            assert!(err.is_err());
        }
    }

    fn found(model: &str) -> Found {
        let mut node = AiNode::new(ProviderKind::Ollama);
        node.model = Some(model.into());
        node.capabilities = vec![Capability::Chat];
        Found {
            id: format!("ollama/{model}"),
            node,
            source: "Ollama".into(),
        }
    }

    fn pick(
        config: &mut Config,
        add_all: bool,
        p: &mut Prompter<std::io::Cursor<String>, Vec<u8>>,
    ) -> Vec<String> {
        let found = vec![found("a"), found("b"), found("c")];
        pick_and_add(config, found, add_all, p, &mut MemoryStore::default()).unwrap()
    }

    #[test]
    fn discover_adds_the_picked_nodes() {
        let mut config = Config::default();
        let mut p = Prompter::scripted("1,3\n");
        assert_eq!(pick(&mut config, false, &mut p), ["ollama/a", "ollama/c"]);
        assert_eq!(config.nodes.len(), 2);
        assert_eq!(config.defaults["chat"], "ollama/a");
        assert!(p.output().contains("Added ollama/c"));
    }

    #[test]
    fn discover_never_overwrites() {
        let mut config = Config::default();
        let mut existing = found("b").node;
        existing.endpoint = Some("http://mine".into());
        config.nodes.insert("ollama/b".into(), existing.clone());
        let mut p = Prompter::scripted("all\n");
        assert_eq!(pick(&mut config, false, &mut p), ["ollama/a", "ollama/c"]);
        assert_eq!(config.nodes["ollama/b"], existing);
        assert!(p.output().contains("(already configured)"));
    }

    #[test]
    fn discover_keeps_the_first_of_two_with_the_same_id() {
        let mut config = Config::default();
        let mut second = found("a");
        second.node.endpoint = Some("http://second".into());
        let mut p = Prompter::non_interactive();
        let added = pick_and_add(
            &mut config,
            vec![found("a"), second],
            true,
            &mut p,
            &mut MemoryStore::default(),
        );
        assert_eq!(added.unwrap(), ["ollama/a"]);
        assert_eq!(config.nodes["ollama/a"].endpoint, None);
        assert!(p.output().contains("Skipped ollama/a"), "{}", p.output());
    }

    #[test]
    fn discover_without_a_terminal_only_lists_unless_told_to_add() {
        let mut config = Config::default();
        let mut p = Prompter::non_interactive();
        assert!(pick(&mut config, false, &mut p).is_empty());
        assert!(config.nodes.is_empty());
        assert!(p.output().contains("--add-all"), "{}", p.output());
        assert_eq!(pick(&mut config, true, &mut p).len(), 3);
    }

    #[test]
    fn discover_enter_or_end_of_input_adds_nothing() {
        for answer in ["\n", ""] {
            let mut config = Config::default();
            assert!(pick(&mut config, false, &mut Prompter::scripted(answer)).is_empty());
            assert!(config.nodes.is_empty());
        }
    }

    #[test]
    fn azure_consent_is_remembered_and_never_assumed() {
        let (mut config, mut store) = (Config::default(), MemoryStore::default());
        let mut p = Prompter::non_interactive();
        assert!(!azure_consent(&mut config, "Use az?", &mut p, &mut store).unwrap());
        let mut p = Prompter::scripted("n\n");
        assert!(!azure_consent(&mut config, "Use az?", &mut p, &mut store).unwrap());
        assert!(config.consents.is_empty());
        let mut p = Prompter::scripted("y\n");
        assert!(azure_consent(&mut config, "Use az?", &mut p, &mut store).unwrap());
        assert!(store.saved.unwrap().consents["azure-cli"]);
    }

    #[test]
    fn a_discovered_connection_wins_over_a_half_given_one() {
        let mut draft = NodeDraft::new(ProviderKind::AzureOpenAi);
        draft.deployment = Some("typo".into());
        draft.api_version = Some("2025-04-01-preview".into());
        let mut node = AiNode::new(ProviderKind::AzureOpenAi);
        node.endpoint = Some("https://x.openai.azure.com".into());
        node.deployment = Some("pictures".into());
        node.capabilities = vec![Capability::Image];
        use_found(&mut draft, &node);
        assert_eq!(draft.deployment.as_deref(), Some("pictures"));
        assert_eq!(draft.api_version.as_deref(), Some("2025-04-01-preview"));
        assert_eq!(draft.capabilities, [Capability::Image]);
        assert!(draft.missing().is_empty());
    }

    // --- menu ---------------------------------------------------------------

    async fn menu(config: &mut Config, input: &str) -> String {
        let mut p = Prompter::scripted(input);
        menu_with(config, &mut p, &mut MemoryStore::default())
            .await
            .unwrap();
        p.output()
    }

    #[tokio::test]
    async fn menu_ends_on_quit_enter_and_end_of_input() {
        for input in ["7\n", "\n", "quit\n", ""] {
            let out = menu(&mut Config::default(), input).await;
            assert_eq!(out.matches("What next?").count(), 1, "{input:?}: {out}");
            assert!(out.contains("No nodes configured yet"), "{out}");
        }
    }

    #[tokio::test]
    async fn menu_adds_a_node_and_shows_it() {
        let mut config = Config::default();
        let out = menu(&mut config, "1\n2\nclaude-x\n\n\n7\n").await;
        assert!(config.nodes.contains_key("anthropic/claude-x"));
        assert!(out.contains("Chat Nodes:"), "{out}");
    }

    #[tokio::test]
    async fn menu_without_nodes_has_nothing_to_edit() {
        let out = menu(&mut Config::default(), "2\n7\n").await;
        assert!(out.contains("Add a node first"), "{out}");
        assert_eq!(out.matches("What next?").count(), 2, "{out}");
    }

    #[tokio::test]
    async fn menu_survives_a_refusal_and_an_error() {
        let mut config = config_with_openai();
        // Remove, the first node, no. Then edit it, with a model whose id is taken.
        let mut other = config.nodes["openai/gpt-x"].clone();
        other.model = Some("gpt-y".into());
        other.alias = None;
        config.nodes.insert("openai/gpt-y".into(), other);
        let out = menu(&mut config, "3\n1\nn\n2\n1\ngpt-y\n\n\n\n\n7\n").await;
        assert_eq!(config.nodes.len(), 2);
        assert!(out.contains("already exists"), "{out}");
        assert_eq!(out.matches("What next?").count(), 3, "{out}");
    }

    #[tokio::test]
    async fn menu_sets_a_default_among_capable_nodes() {
        let mut config = config_with_openai();
        config.defaults.clear();
        // Only chat can be picked, and only one node can do it.
        menu(&mut config, "4\n1\n1\n7\n").await;
        assert_eq!(config.defaults["chat"], "openai/gpt-x");
    }
}
