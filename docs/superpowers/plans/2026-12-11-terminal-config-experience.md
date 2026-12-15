# Terminal-first Configuration Experience Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the full-screen ratatui config dashboard with classic commands and line-based guided prompts that work in every shell, exposed as public library API for dependent tools.

**Architecture:** The provider/field/auth rules now locked inside `src/tui/forms.rs` move to a terminal-free module (`node_build.rs`). A small `Prompter` reads lines from injected handles, so every guided flow is unit-tested with scripted input. Flows (`config_flow.rs`) take plain option structs; `config_tui.rs` re-exports them as public API and the clap layer in `cli.rs`/`commands/ai.rs` only fills the structs. `src/tui/` and `ratatui` are deleted last, once nothing references them.

**Tech Stack:** Rust 2024 (MSRV 1.89), clap derive, tokio, anyhow, colored, `rpassword` (new, hidden line input without raw key events).

**Spec:** `docs/superpowers/specs/2026-12-11-terminal-config-experience-design.md`

## Global Constraints

- No em-dashes (U+2014) anywhere: code, comments, help text, tests, docs. Check with `grep -rn $'\u2014' src docs README.md CHANGELOG.md MIGRATION.md INSTALL.md CLAUDE.md` on changed files.
- `cargo fmt --all -- --check && cargo clippy -- -D warnings && cargo test` must pass at the end of every task. Also `cargo build --no-default-features --lib` and `cargo build --no-default-features --features config-tui --lib`.
- Every error message is actionable: what failed, which node or flag, what to run next.
- Public signatures in `config_tui.rs` do not change: `run_interactive_config(&mut Config, &[&str]) -> Result<bool>`, `add_node_interactive(&mut Config) -> Result<Option<String>>`, `edit_node_interactive(&mut Config, &str) -> Result<()>`, and every other existing `pub fn` there.
- The feature name `config-tui` stays. All new modules are gated on it.
- No raw-mode key handling. Prompts are lines read with `BufRead::read_line`.
- No prompt when not interactive (interactive = stdin and stdout are both terminals).
- Secrets never appear as flag values.
- All config-mutating commands operate on the global config (`Config::load_global()`), as today.
- The working tree holds uncommitted managed-identity work (`src/managed_identity.rs` and diffs in 15 files). Preserve it. `managed_identity` must remain an auth choice for Azure OpenAI and Microsoft Foundry.
- Commit steps need Kristofer's go-ahead (see Execution Handoff in the conversation). Until then, skip the commit step and continue.

## Review Focus

1. Input ends mid-prompt (Ctrl-D, Ctrl-Z, closed stdin): the flow cancels and nothing is saved. Tests in Tasks 1 and 4.
2. Answers arrive with `\r\n` (PowerShell, cmd) or surrounding spaces: they are trimmed and accepted. Test in Task 1.
3. A flag that does not apply to the provider (for example `--deployment` with `openai`): error naming the flag and the provider, nothing saved. Test in Task 2.
4. `--set` with an unknown key or invalid value, combined with otherwise valid flags: error, and no part of the change is saved. Tests in Tasks 4 and 5.
5. Rename through `edit` when the node has no keychain secret, or the `keychain` feature is off: the rename still succeeds. Test in Task 3.

## File Structure

| File | Responsibility |
| --- | --- |
| `src/prompt.rs` (new, `pub(crate)`) | `Prompter`: line prompts over injected reader/writer. |
| `src/node_build.rs` (new, `pub(crate)`, types re-exported) | Per-provider field rules, auth choices, `NodeDraft` to `(id, AiNode)`. Port of `tui/forms.rs` logic. |
| `src/node_actions.rs` (new, `pub(crate)`) | Moved from `tui/actions.rs`, plus `rename_node`. |
| `src/config_flow.rs` (new, `pub(crate)`) | Add, edit, remove, default, discover and menu flows, written against `Prompter`. |
| `src/config_tui.rs` (modify) | Public option structs and functions; the three existing interactive functions rewired. |
| `src/azure_discover.rs` (modify) | Subscription-scoped listing that never runs `az account set`. |
| `src/cli.rs`, `src/commands/ai.rs`, `src/main.rs` (modify) | Clap surface, aliases, legacy routes. |
| `src/tui/` (delete) | Removed in Task 7. |

---

### Task 1: Prompter

**Files:**
- Create: `src/prompt.rs`
- Modify: `src/lib.rs` (add `#[cfg(feature = "config-tui")] pub(crate) mod prompt;`), `Cargo.toml` (add `rpassword` as optional dep in `config-tui`; use `cargo add rpassword --optional` for the latest version)

**Interfaces:**
- Produces:

```rust
pub(crate) struct Prompter<R: BufRead, W: Write> { /* reader, writer, interactive: bool, hidden_secrets: bool */ }
/// Marker error for "user cancelled" (EOF). Flows map it to Ok(None)/no save.
#[derive(Debug, thiserror::Error)] #[error("cancelled")] pub(crate) struct Cancelled;

impl Prompter<StdinLock<'static>, Stdout> { pub(crate) fn stdio() -> Self; } // interactive = both are terminals; hidden_secrets = true
impl<R: BufRead, W: Write> Prompter<R, W> {
    pub(crate) fn scripted(reader: R, writer: W) -> Self;          // interactive = true, hidden_secrets = false
    pub(crate) fn non_interactive(reader: R, writer: W) -> Self;   // interactive = false
    pub(crate) fn is_interactive(&self) -> bool;
    pub(crate) fn say(&mut self, line: &str) -> Result<()>;
    pub(crate) fn text(&mut self, label: &str, default: Option<&str>) -> Result<String>;      // "" allowed only when default is Some
    pub(crate) fn optional(&mut self, label: &str, default: Option<&str>) -> Result<Option<String>>; // "-" clears, "" keeps default
    pub(crate) fn choose(&mut self, label: &str, options: &[String], default: Option<usize>) -> Result<usize>;
    pub(crate) fn choose_many(&mut self, label: &str, count: usize) -> Result<Vec<usize>>;   // "1,3", "all", "" = none
    pub(crate) fn confirm(&mut self, label: &str, default: bool) -> Result<bool>;
    pub(crate) fn secret(&mut self, label: &str) -> Result<String>; // rpassword::read_password when hidden_secrets, else a normal line
}
```

Output format (spec's prompt rule): `choose` prints the label line, then `  N) option` lines, then `Choose [1-N] (D): ` with `(D)` only when a default exists. `confirm` prints `label [Y/n]: ` or `label [y/N]: `. `text` prints `label (default): ` or `label: `. Invalid input prints one line starting with `  ` and the reason, then asks again. EOF (`read_line` returns 0) returns `Err(Cancelled.into())`.

- [ ] **Step 1: Write the failing tests** in `src/prompt.rs` `mod tests`, using `Prompter::scripted(Cursor::new(input), Vec::new())`:

```rust
#[test] fn choose_accepts_number()            // "2\n" over 3 options -> 1
#[test] fn choose_bare_enter_takes_default()  // "\n", default Some(0) -> 0
#[test] fn choose_reasks_on_garbage()         // "x\n9\n2\n" -> 1; output contains "between 1 and 3"
#[test] fn crlf_and_spaces_are_trimmed()      // text: "  hello \r\n" -> "hello"; choose: "2\r\n" -> 1
#[test] fn eof_is_cancelled()                 // "" -> err.downcast_ref::<Cancelled>().is_some() for text, choose, confirm
#[test] fn confirm_defaults()                 // "\n" with default true -> true; "n\n" -> false; "YES\n" -> true
#[test] fn choose_many_parses()               // "1,3\n" count 4 -> [0,2]; "all\n" -> [0,1,2,3]; "\n" -> []; "1,9\n2\n" -> [1]
#[test] fn optional_dash_clears()             // "-\n" with default Some("x") -> None; "\n" -> Some("x")
#[test] fn text_requires_value_without_default() // "\nfoo\n" -> "foo"
```

- [ ] **Step 2: Run** `cargo test --lib prompt::` and confirm they fail to compile.
- [ ] **Step 3: Implement `Prompter`** as specified above.
- [ ] **Step 4: Run** `cargo test --lib prompt::`. Expected: all pass. Run the Global Constraints gate.
- [ ] **Step 5: Commit** `feat: line-based Prompter for config flows`.

### Task 2: Node building rules

**Files:**
- Create: `src/node_build.rs`
- Modify: `src/lib.rs` (`#[cfg(feature = "config-tui")] pub(crate) mod node_build;`)
- Reference (read, do not edit): `src/tui/forms.rs` lines 56-72, 167-215, 313-460, 620-665

**Interfaces:**
- Produces:

```rust
#[non_exhaustive] #[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthChoice { Env, ApiKey, Keychain, AzureCli, GcloudCli, ManagedIdentity }
impl FromStr for AuthChoice   // accepts "api-key" and "api_key" forms; error lists valid values
impl Display for AuthChoice   // hyphenated: "api-key", "azure-cli", ...

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field { Model, Endpoint, Deployment, ApiVersion, Binary, Project, Location }
impl Field { pub(crate) fn flag(self) -> &'static str; /* "--model" ... */ pub(crate) fn label(self) -> &'static str; }

pub(crate) struct FieldRule { pub field: Field, pub required: bool, pub default: Option<&'static str>, pub hint: Option<&'static str> }
pub(crate) const PROVIDER_ORDER: [ProviderKind; 8];           // same order as forms.rs
pub(crate) const LOCAL_AGENT_BINARIES: [&str; 3];
pub(crate) fn field_rules(provider: &ProviderKind) -> Vec<FieldRule>;  // prompt order
pub(crate) fn auth_choices(provider: &ProviderKind) -> Vec<AuthChoice>;
pub(crate) fn default_auth(provider: &ProviderKind) -> Option<AuthChoice>;
pub(crate) fn env_var_for(provider: &ProviderKind) -> &'static str;
pub(crate) fn default_capabilities(provider: &ProviderKind, model: &str) -> Vec<Capability>;

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct NodeDraft {
    pub provider: Option<ProviderKind>,
    pub model: Option<String>, pub endpoint: Option<String>, pub deployment: Option<String>,
    pub api_version: Option<String>, pub binary: Option<String>, pub project: Option<String>, pub location: Option<String>,
    pub auth: Option<AuthChoice>, pub key: Option<String>,
    pub alias: Option<String>, pub capabilities: Vec<Capability>,
}
impl NodeDraft {
    pub(crate) fn from_node(node: &AiNode) -> Self;                 // key = Some(k) only for Auth::ApiKey(k)
    pub(crate) fn get(&self, f: Field) -> Option<&str>;
    pub(crate) fn set(&mut self, f: Field, v: Option<String>);
    pub(crate) fn inapplicable(&self) -> Vec<Field>;                // set fields with no rule for the provider
    pub(crate) fn missing(&self) -> Vec<Field>;                     // required fields that are None/blank (after defaults)
    pub(crate) fn build(&self) -> Result<(String, AiNode)>;         // id + node; base for edit is passed via build_onto
    pub(crate) fn build_onto(&self, base: &AiNode) -> Result<(String, AiNode)>; // keeps base.node_defaults and other fields the draft does not model
}
```

Rules to carry over exactly from `forms.rs` (these are the spec's "exactly what forms.rs encodes today"):

| Provider | Fields in order (R = required) | Auth choices (default first shown) | Id |
| --- | --- | --- | --- |
| openai | model R, endpoint | env (default), api-key, keychain | `openai/{model}` |
| anthropic | model R | env (default), api-key, keychain | `anthropic/{model}` |
| typesafe | model R (default `typesafe::DEFAULT_MODEL`), endpoint (dropped when equal to `typesafe::DEFAULT_ENDPOINT`) | env (default), api-key, keychain | `typesafe/{model}` |
| azure-openai | endpoint R, deployment R, api-version | api-key, keychain, azure-cli (default), managed-identity | `azure-openai/{deployment}` |
| microsoft-foundry | endpoint R, model R, api-version | same as azure-openai | `microsoft-foundry/{model}` |
| vertex-ai | project R, location R (default `us-central1`), model R | gcloud-cli (default) | `vertex-ai/{model}` |
| ollama | endpoint (default `http://localhost:11434`, dropped when equal), model R | none | `ollama/{model}` |
| local-agent | binary R (one of claude, codex, copilot) | none | `local-agent/{binary}` |

`build` errors: provider missing; any `inapplicable()` field (`"--deployment does not apply to openai nodes (it takes: --model, --endpoint)"`); any `missing()` field; `ApiKey` auth without `key`; auth not in `auth_choices(provider)`; capability not in `provider.supported_capabilities()`; empty capabilities fall back to `default_capabilities`. `Env` auth maps to `Auth::Env(env_var_for(provider))`. `Keychain` maps to `Auth::Keychain(true)` (the caller stores `key` in the keychain; see Task 4).

- [ ] **Step 1: Write the failing tests.** Port every `to_node`/`from_node`/auth test from `src/tui/forms.rs` `mod tests` to `NodeDraft`, keeping their assertions. Add:

```rust
#[test] fn inapplicable_flag_is_an_error() {
    let d = NodeDraft { provider: Some(ProviderKind::OpenAi), model: Some("gpt-x".into()), deployment: Some("d".into()), ..Default::default() };
    let e = d.build().unwrap_err().to_string();
    assert!(e.contains("--deployment") && e.contains("openai"));
}
#[test] fn missing_lists_every_required_flag() // azure-openai with nothing set -> missing() == [Endpoint, Deployment]
#[test] fn managed_identity_is_offered_for_azure_and_foundry_only()
#[test] fn auth_choice_parses_both_spellings()  // "api-key" and "api_key" -> ApiKey; "nope" errors listing choices
#[test] fn build_onto_keeps_node_defaults()     // base with node_defaults {"image.quality":"high"} survives a model change
#[test] fn unsupported_capability_is_an_error() // anthropic + Capability::Image
```

- [ ] **Step 2: Run** `cargo test --lib node_build::`; expect compile failure.
- [ ] **Step 3: Implement `node_build.rs`** per the interface and table.
- [ ] **Step 4: Run** `cargo test --lib node_build::` (pass) and the gate.
- [ ] **Step 5: Commit** `feat: terminal-free node building rules`.

### Task 3: Node actions and rename

**Files:**
- Create: `src/node_actions.rs` (move the whole content and tests of `src/tui/actions.rs`; leave `src/tui/actions.rs` as `pub use crate::node_actions::*;` until Task 7)
- Modify: `src/lib.rs`

**Interfaces:**
- Produces (first four unchanged from `tui/actions.rs`):

```rust
pub(crate) fn upsert_node(config: &mut Config, id: String, node: AiNode) -> Vec<String>;
pub(crate) fn delete_node(config: &mut Config, id: &str) -> Result<()>;
pub(crate) fn set_capability_default(config: &mut Config, cap_key: &str, node_id: &str) -> Result<()>;
pub(crate) fn set_node_default(config: &mut Config, node_id: &str, key: &str, value: Option<&str>) -> Result<()>;
/// Replace `old_id` with `new_id` -> `node`, rewriting every `defaults` and `fallbacks` entry that
/// named `old_id`, and moving the keychain secret when the node uses keychain auth.
pub(crate) fn rename_node(config: &mut Config, old_id: &str, new_id: &str, node: AiNode) -> Result<()>;
```

`rename_node`: error when `new_id` exists (`"node 'X' already exists; remove it first or pick another model"`). Keychain move = read old secret, store under `new_id`, delete old; a missing secret or a build without the `keychain` feature is not an error (skip silently).

- [ ] **Step 1: Write the failing tests** in `node_actions.rs`:

```rust
#[test] fn rename_carries_defaults_and_fallbacks() // defaults.chat = old, fallbacks.chat = [other, old] -> both name new; old absent from nodes
#[test] fn rename_to_existing_id_errors()          // config unchanged afterwards
#[test] fn rename_without_keychain_secret_succeeds() // node.auth = Keychain(true), no stored secret -> Ok
```

- [ ] **Step 2: Run** `cargo test --lib node_actions::`; expect failure on the new tests.
- [ ] **Step 3: Move the file and implement `rename_node`.**
- [ ] **Step 4: Run** `cargo test` (the moved tests and the TUI still pass) and the gate.
- [ ] **Step 5: Commit** `refactor: move node actions out of tui, add rename`.

### Task 4: Add flow and its public API

**Files:**
- Create: `src/config_flow.rs`
- Modify: `src/config_tui.rs` (public types and `add_node`), `src/lib.rs`

**Interfaces:**
- Consumes: `Prompter`, `Cancelled` (Task 1); `NodeDraft`, `AuthChoice`, `field_rules`, `auth_choices`, `default_auth`, `default_capabilities`, `PROVIDER_ORDER` (Task 2); `upsert_node`, `set_capability_default`, `set_node_default` (Task 3).
- Produces, public in `config_tui`:

```rust
pub use crate::node_build::AuthChoice;

#[non_exhaustive] #[derive(Debug, Clone, Default)]
pub struct AddNodeOptions {
    pub provider: Option<ProviderKind>,
    pub model: Option<String>, pub endpoint: Option<String>, pub deployment: Option<String>,
    pub api_version: Option<String>, pub binary: Option<String>, pub project: Option<String>, pub location: Option<String>,
    pub auth: Option<AuthChoice>,
    /// The API key, already read by the caller (for example from stdin). Never a flag value.
    pub key: Option<String>,
    pub alias: Option<String>,
    pub capabilities: Vec<Capability>,
    /// Capabilities to make this node the default for.
    pub default_for: Vec<Capability>,
    /// Node default parameters as (key, value), validated through `params`.
    pub node_defaults: Vec<(String, String)>,
    /// Overwrite an existing node with the same id.
    pub force: bool,
    /// Command prefix used in hints, default "ailloy ai config".
    pub command_prefix: Option<String>,
}

/// Add a node from options, prompting for whatever is missing when interactive.
/// Saves the config. Returns the node id, or None when the user cancelled.
pub async fn add_node(config: &mut Config, opts: AddNodeOptions) -> Result<Option<String>>;
```

- Produces, crate-internal in `config_flow`:

```rust
pub(crate) async fn add_node_with<R: BufRead, W: Write>(config: &mut Config, opts: AddNodeOptions, p: &mut Prompter<R, W>, save: bool) -> Result<Option<String>>;
pub(crate) fn prefix(opt: &Option<String>) -> &str; // "ailloy ai config" fallback
```

Behavior of `add_node_with`:
1. Build a `NodeDraft` from `opts`. Not interactive: if provider is missing or `missing()` is non-empty, or auth needs a key and `key` is None, return one error listing each missing flag and an example (`"{prefix} add azure-openai --endpoint <url> --deployment <name>"`); for a missing key say `--key-stdin`.
2. Interactive: prompt, in this order, only for values not supplied: provider (`choose` over `PROVIDER_ORDER`); for azure-openai, microsoft-foundry and ollama, `confirm` the discovery offer (wired in Task 6; until then skip the offer); each field in `field_rules` (`text` for required, `optional` otherwise; `choose` for local-agent binary); auth (`choose`, default `default_auth`; skipped when the provider has no choices); key via `secret` when auth is api-key or keychain; capabilities (`text` with default = comma-joined `default_capabilities`, parsed comma-separated, re-ask on unknown or unsupported); alias (`optional`).
3. `draft.build()`. Existing id without `force`: error `"node '{id}' already exists; use '{prefix} edit {id}' to change it, or --force to replace it"`. Alias already used by another node (as alias or id): error naming the owner.
4. Validate every `node_defaults` pair (through `set_node_default` on a scratch clone of the config) and every `default_for` capability (node must have it) before mutating `config`. On any error nothing is changed.
5. Keychain auth with a key: `set_keychain_secret(id, key)`; without the `keychain` feature, error telling the user to choose api-key or env.
6. `upsert_node`; apply `default_for`. Interactive and `default_for` empty: for each capability of the node whose default is another node, `confirm("Make it the default for {cap}?", true)`. (`upsert_node` already claims unset defaults.)
7. `config.save()` when `save`. Print `✓ Added {id} (alias: {alias})`, one `✓ Default for {cap}: {id}` per default set, and `  Test it: {app} ai test` where `{app}` is the first word of the prefix.
8. `Cancelled` at any prompt: print `Cancelled, nothing saved.` and return `Ok(None)`.

- [ ] **Step 1: Write the failing tests** in `config_flow.rs` (use `Config::default()`, `save: false`, `Prompter::scripted` or `non_interactive`):

```rust
#[tokio::test] async fn add_from_flags_only_needs_no_input()
// non_interactive, opts: OpenAi, model "gpt-x" -> Some("openai/gpt-x"); node auth == Env("OPENAI_API_KEY"); defaults.chat == "openai/gpt-x"
#[tokio::test] async fn add_non_interactive_lists_missing_flags()
// AzureOpenAi, nothing else -> error contains "--endpoint" and "--deployment"; config.nodes empty
#[tokio::test] async fn add_guided_azure_matches_spec_sketch()
// scripted "3\nhttps://mklab.openai.azure.com\ngpt-6.1-terra\n\n\n\nterra\n" (provider, endpoint, deployment, api-version blank, auth default, capabilities default, alias)
// -> Some("azure-openai/gpt-6.1-terra"), auth AzureCli(true), alias Some("terra"), capabilities [Chat]
#[tokio::test] async fn add_prompts_only_for_missing_values()
// opts: provider Anthropic, model "claude-x"; scripted "\n\n\n" (auth, capabilities, alias) -> output never contains "Provider:"
#[tokio::test] async fn add_cancelled_on_eof_saves_nothing()   // scripted "3\n" -> Ok(None), nodes empty
#[tokio::test] async fn add_existing_id_requires_force()       // error contains "edit" and "--force"; with force -> replaced
#[tokio::test] async fn add_bad_node_default_changes_nothing() // node_defaults [("image.nope","x")] -> Err; nodes empty; defaults empty
#[tokio::test] async fn add_alias_collision_errors()
#[tokio::test] async fn add_api_key_auth_without_key_non_interactive_errors() // error mentions "--key-stdin"
```

- [ ] **Step 2: Run** `cargo test --lib config_flow::`; expect compile failure.
- [ ] **Step 3: Implement** `add_node_with`, `AddNodeOptions`, and `config_tui::add_node` (builds `Prompter::stdio()`, `save: true`).
- [ ] **Step 4: Run** `cargo test --lib config_flow::` (pass) and the gate.
- [ ] **Step 5: Commit** `feat: flag-driven and guided add_node`.

### Task 5: Edit, remove and default flows

**Files:**
- Modify: `src/config_flow.rs`, `src/config_tui.rs`

**Interfaces:**
- Consumes: Tasks 1-4, `rename_node`, `delete_node`.
- Produces, public in `config_tui`:

```rust
#[non_exhaustive] #[derive(Debug, Clone, Default)]
pub struct EditNodeOptions {
    pub model: Option<String>, pub endpoint: Option<String>, pub deployment: Option<String>,
    pub api_version: Option<String>, pub binary: Option<String>, pub project: Option<String>, pub location: Option<String>,
    pub auth: Option<AuthChoice>, pub key: Option<String>,
    pub alias: Option<String>, pub clear_alias: bool,
    /// Replaces the node's capability list when non-empty.
    pub capabilities: Vec<Capability>,
    pub default_for: Vec<Capability>,
    pub node_defaults: Vec<(String, String)>, pub unset_node_defaults: Vec<String>,
    pub command_prefix: Option<String>,
}
impl EditNodeOptions { pub fn has_changes(&self) -> bool; } // ignores command_prefix

/// Returns the node's id after the edit (it changes when the model, deployment or binary changes).
pub async fn edit_node(config: &mut Config, id_or_alias: &str, opts: EditNodeOptions) -> Result<String>;
/// Returns false when the user declined. `yes` skips the confirmation.
pub fn remove_node(config: &mut Config, id_or_alias: &str, yes: bool) -> Result<bool>;
/// Returns the canonical node id.
pub fn set_default_node(config: &mut Config, capability: &str, id_or_alias: &str) -> Result<String>;
```

- Produces, crate-internal: `edit_node_with(config, id_or_alias, opts, p, save)`, `remove_node_with(config, id_or_alias, yes, p, save)`.

Behavior:
- Unknown node everywhere: `"node '{x}' not found; see '{prefix} list'"`.
- `edit_node_with` with `has_changes()`: start from `NodeDraft::from_node`, overlay the options, `build_onto(existing)`. Same validate-then-mutate rule as Task 4 step 4. If the id changed: `rename_node`, and print `✓ Renamed {old} to {new} (defaults, fallbacks and keychain key carried over)`. Else replace the node in place. Print `✓ Updated {id}`.
- `edit_node_with` without changes: interactive walks every field in `field_rules`, then auth, capabilities and alias, each prompt showing the current value as default (Enter keeps; `-` clears an optional one), then applies as above. Not interactive: error `"nothing to change; pass flags (see '{prefix} edit --help')"`.
- `remove_node_with`: without `yes`, interactive `confirm("Remove {id}?", false)`; not interactive: error `"pass --yes to remove '{id}' without confirmation"`. On removal print `✓ Removed {id}` and one line per default or fallback that was cleared (compute before calling `delete_node`).
- `set_default_node`: resolve alias, `set_capability_default`, save.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn edit_flag_changes_endpoint_in_place()        // id unchanged, endpoint updated, node_defaults kept
#[tokio::test] async fn edit_model_renames_and_carries_defaults()    // defaults.chat follows to "openai/new"; old id gone; returns new id
#[tokio::test] async fn edit_set_and_unset_node_defaults()
#[tokio::test] async fn edit_bad_set_changes_nothing()               // opts: endpoint + node_defaults [("chat.temperature","hot")] -> Err; endpoint unchanged
#[tokio::test] async fn edit_guided_enter_keeps_everything()         // scripted all "\n" -> node equal to the original
#[tokio::test] async fn edit_no_changes_non_interactive_errors()
#[tokio::test] async fn edit_by_alias_resolves()
#[test] fn remove_requires_yes_when_not_interactive()                // Err mentions "--yes"; node still present
#[test] fn remove_confirm_no_keeps_node()                            // scripted "n\n" -> Ok(false)
#[test] fn remove_reports_cleared_defaults()                         // output contains "chat"
#[test] fn set_default_rejects_missing_capability()                  // image default on a chat-only node
```

- [ ] **Step 2: Run** `cargo test --lib config_flow::`; expect failures.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** tests (pass) and the gate.
- [ ] **Step 5: Commit** `feat: edit, remove and default flows`.

### Task 6: Discovery

**Files:**
- Modify: `src/azure_discover.rs`, `src/config_flow.rs`, `src/config_tui.rs`
- Reference: `src/tui/mod.rs:263-426` (current sequence), `src/discover.rs`

**Interfaces:**
- Produces in `azure_discover` (existing functions stay; these add an explicit subscription and never call `az account set`):

```rust
pub async fn list_openai_resources_in(subscription: Option<&str>) -> Result<Vec<AzCognitiveAccount>>;
pub async fn list_foundry_resources_in(subscription: Option<&str>) -> Result<Vec<AzCognitiveAccount>>;
pub async fn list_deployments_in(subscription: Option<&str>, resource_group: &str, account_name: &str) -> Result<Vec<AzDeployment>>;
/// Pure: the (id, node) ailloy would create for a deployment on a resource. Foundry endpoints get
/// ".cognitiveservices.azure.com" replaced with ".services.ai.azure.com"; auth is AzureCli(true).
pub fn node_for_deployment(kind: &ProviderKind, resource: &AzCognitiveAccount, deployment: &AzDeployment) -> Result<(String, AiNode)>;
```

Each `_in` function appends `--subscription <id>` to the `az` arguments when `Some`.

- Produces, public in `config_tui`:

```rust
#[non_exhaustive] #[derive(Debug, Clone, Default)]
pub struct DiscoverOptions {
    /// Sources. All false means all sources.
    pub azure: bool, pub local: bool, pub env: bool,
    pub subscription: Option<String>, pub resource: Option<String>,
    /// Add every newly found node without asking.
    pub add_all: bool,
    pub command_prefix: Option<String>,
}
/// Returns the ids that were added.
pub async fn discover(config: &mut Config, opts: DiscoverOptions) -> Result<Vec<String>>;
```

- Produces, crate-internal: a seam so the flow is testable without `az`:

```rust
pub(crate) struct Found { pub id: String, pub node: AiNode, pub source: String }
pub(crate) async fn pick_and_add<R: BufRead, W: Write>(config: &mut Config, found: Vec<Found>, add_all: bool, p: &mut Prompter<R, W>, save: bool) -> Result<Vec<String>>;
```

Behavior:
- Gathering. Env: `discover::discover_env_keys()`. Local: `discover_local()` and `discover_ollama(None)`; a failure of one source prints a dimmed note and continues. Azure: consent through the existing `check_consent`/`consents` map with key `consent_keys::AZURE_CLI`. Interactive and undecided: `confirm("Use the Azure CLI (az) to list your resources?", true)` and remember a yes (save consents to the global config). Not interactive and undecided: skip Azure and print `Azure skipped: run '{prefix} discover --azure' in a terminal once to allow the az CLI`. Declined: skip.
- Azure scope. Subscription: `opts.subscription`, else interactive `choose` over `list_subscriptions()` with the `is_default` one as default, else `None` (az default). Resources: both kinds; filter by `opts.resource` (name match) when given; interactive with more than one resource: `choose`, with a last option `all resources`. Deployments of the chosen resources become `Found` via `node_for_deployment`. No subscriptions: error `"no enabled Azure subscriptions found, run 'az login' first"`.
- `pick_and_add`: print `Found N:` then numbered lines `id  capabilities  source`, with `(already configured)` on ids present in `config.nodes`. Those are never added or overwritten. Interactive: `choose_many("Add which? (e.g. 1,3 or all, Enter for none)")`. Not interactive: add all new when `add_all`, else print `Nothing added. Re-run with --add-all, or in a terminal to pick.` Added nodes go through `upsert_node`; print `✓ Added {id}` each. Interactive: for each capability where the added node did not become default, no question (keep it quiet); defaults that were unset are claimed by `upsert_node` and reported.
- Wire the Task 4 discovery offer: in guided add, for azure-openai and microsoft-foundry a yes runs the Azure gathering for that provider kind and a single `choose` over the found deployments, then continues the add flow with the draft prefilled (auth, alias and capabilities are still asked). For ollama a yes lists `discover_ollama` models and prefills the model.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn node_for_deployment_foundry_rewrites_endpoint()  // "https://x.cognitiveservices.azure.com/" -> endpoint "https://x.services.ai.azure.com", id "microsoft-foundry/{model}", auth AzureCli(true)
#[test] fn node_for_deployment_azure_uses_deployment_name() // id "azure-openai/{deployment}", capabilities from capabilities_for_deployment
#[tokio::test] async fn pick_and_add_adds_selection()       // 3 found, scripted "1,3\n" -> two ids added, second untouched
#[tokio::test] async fn pick_and_add_never_overwrites()     // found id exists with a different endpoint; "all\n" -> existing node unchanged; output has "(already configured)"
#[tokio::test] async fn pick_and_add_non_interactive_lists_only() // add_all false -> Ok(vec![]), nodes empty
#[tokio::test] async fn pick_and_add_add_all()              // non_interactive, add_all true -> every new id added
#[tokio::test] async fn pick_and_add_enter_adds_none()
```

- [ ] **Step 2: Run** the tests; expect failures.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** tests (pass) and the gate. Manual check when `az` is logged in: `cargo run -- ai config discover --azure` lists deployments, and `az account show` reports the same default subscription before and after.
- [ ] **Step 5: Commit** `feat: discover command flow without changing the az default subscription`.

### Task 7: Menu, rewire the entry points, delete the dashboard

**Files:**
- Modify: `src/config_flow.rs`, `src/config_tui.rs`, `src/lib.rs`, `Cargo.toml`
- Delete: `src/tui/` (all five files)

**Interfaces:**
- Produces, crate-internal:

```rust
/// One connectivity check, moved from tui/mod.rs run_test (20 s timeout; TypeSafe nodes use a yes/no eval).
pub(crate) async fn test_node(node: &AiNode) -> std::result::Result<String, String>;
pub(crate) async fn menu_with<R: BufRead, W: Write>(config: &mut Config, p: &mut Prompter<R, W>, save: bool) -> Result<()>;
```

Behavior:
- `menu_with` loops: print the node table (`print_nodes_list`, or `No nodes configured yet.`), then `choose("What next?", ["Add a node", "Edit a node", "Remove a node", "Set a default", "Discover nodes", "Test a node", "Quit"], Some(6))`. Edit, remove, default and test first `choose` a node (and a capability for default); with no nodes they say so and return to the menu. Each action calls the `_with` flow from Tasks 4-6. An action's error is printed (`✗ {error:#}`) and the loop continues. `Cancelled` inside an action returns to the menu; `Cancelled` at the menu itself, or Quit, ends it.
- `run_interactive_config`: interactive runs `menu_with` on `Config::load_global()` (the passed config is still ignored, as today); otherwise `print_ai_status("ailloy", capability_columns)` plus one hint line `Configure with: ailloy ai config add | edit | remove | discover`. Returns `Ok(false)`.
- `add_node_interactive`: `add_node(config, AddNodeOptions::default())`; not interactive: error `"this needs a terminal; use 'ailloy ai config add <provider> --help' for the flag form"`.
- `edit_node_interactive`: `edit_node(config, id, EditNodeOptions::default())`, discarding the id.
- Update the doc comments of the three functions and the module header in `config_tui.rs` and `lib.rs` (no mention of ratatui or dashboard).
- `Cargo.toml`: remove `ratatui`; remove `crossterm` if `grep -rn crossterm src` is empty; `config-tui = ["dep:colored", "dep:rpassword"]` (plus crossterm only if still used). Update `Cargo.lock` with `cargo build`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn menu_quit_immediately()               // scripted "7\n" -> Ok; also "\n" (default Quit) and "" (EOF)
#[tokio::test] async fn menu_add_then_quit()                  // scripted "1\n2\nclaude-x\n\n\n\n7\n" -> config has "anthropic/claude-x"
#[tokio::test] async fn menu_edit_with_no_nodes_returns_to_menu() // scripted "2\n7\n" -> output contains "No nodes"
#[tokio::test] async fn menu_action_error_does_not_end_loop() // remove a node, answer "n", then quit
```

- [ ] **Step 2: Run** the tests; expect failures.
- [ ] **Step 3: Implement** the menu and `test_node`, rewire the three entry points, then delete `src/tui/`, its `mod` line in `lib.rs`, and the dependencies. Confirm every test that lived in `src/tui/` and covered kept logic has a counterpart from Tasks 2 and 3; reducer and rendering tests are dropped with the code.
- [ ] **Step 4: Run** `grep -rn "ratatui\|crate::tui\|tui::" src` (expect no hits), then the full gate including both `--no-default-features` builds.
- [ ] **Step 5: Commit** `feat!: replace the config dashboard with a line-based menu`.

### Task 8: CLI surface

**Files:**
- Modify: `src/cli.rs` (`AiConfigCommands`, `NodeCommands`, `DiscoverArgs`), `src/commands/ai.rs`, `src/main.rs:117` (legacy discover), `Cargo.toml` (drop `inquire`)

**Interfaces:**
- Consumes: `config_tui::{add_node, edit_node, remove_node, set_default_node, discover, AddNodeOptions, EditNodeOptions, DiscoverOptions, AuthChoice}`.

Clap surface for `ailloy ai config` (visible names; hidden aliases in parentheses):

| Subcommand | Arguments |
| --- | --- |
| `add` (`add-node`) | `[PROVIDER]` (value parser over the eight provider names), node flags, `--force` |
| `edit` (`edit-node`) | `<NODE>`, node flags, `--unset <KEY>` (repeatable), `--no-alias` |
| `remove` | `<NODE>`, `--yes` / `-y` |
| `delete-node` (hidden, separate variant) | `<NODE>`; removes immediately, as today |
| `list` (`list-nodes`) | none |
| `show` | `[NODE]`; none = whole config (today's `Show`) |
| `show-node` (hidden) | `<NODE>` |
| `default` | `<CAPABILITY> <NODE>` |
| `set-default` (hidden, unchanged) | `<NODE> --task <CAP>`; extend the accepted values to include `eval` |
| `discover` | `--azure`, `--local` (alias `--locally`), `--env`, `--subscription <ID>`, `--resource <NAME>`, `--add-all` |
| `set-key`, `set`, `get`, `unset`, `reset`, `init-local` | unchanged |

Node flags, a shared `#[derive(clap::Args)] struct NodeFlags`: `--model`, `--endpoint`, `--deployment`, `--api-version`, `--binary`, `--project`, `--location`, `--auth <AUTH>` (possible values `env, api-key, keychain, azure-cli, gcloud-cli, managed-identity`), `--key-stdin`, `--alias`, `--capability <CAP>` (repeatable), `--default <CAP>` (repeatable), `--set <KEY=VALUE>` (repeatable). Node arguments keep the `complete_node_ids` completer.

Handler rules in `commands/ai.rs`:
- `--key-stdin` reads one line from stdin, trims it, errors when empty, and puts it in `opts.key`. It conflicts with a guided run only in that stdin is then not a terminal, which the flow already handles.
- `--set` without `=` is an error showing the expected form `--set image.quality=high`.
- `remove` -> `config_tui::remove_node(.., yes)`. `delete-node` and `ailloy nodes remove` -> `remove_node(.., true)`.
- `ailloy nodes add|edit` route to `add_node`/`edit_node` with default options (deprecation note stays).
- `ailloy discover` (top level, hidden): print the existing deprecation-style note pointing to `ailloy ai config discover`, then run it. Map `--locally` to `local`, `--azure` to `azure`, `--all` to all sources.
- `set-key`: replace `inquire::Password` with `Prompter::stdio().secret(..)`; then remove `inquire` from `Cargo.toml` (`cli` feature list and dependency) after `grep -rn inquire src` is empty. `Prompter` is `pub(crate)` in the library, and the binary is a separate crate, so expose `pub fn prompt_secret(label: &str) -> Result<String>` in `config_tui` for this.
- Bare `ailloy ai config` is unchanged in the dispatcher (it already calls `run_interactive_config`).
- Help text: `add` and `edit` get an `after_help` with three examples from the spec (one-command Azure add, guided add, `edit terra --deployment ... --set image.quality=high`), including one PowerShell line-continuation example.

- [ ] **Step 1: Write the failing tests** in `src/cli.rs` `mod tests` using `Cli::try_parse_from`:

```rust
#[test] fn add_parses_spec_example()
// ["ailloy","ai","config","add","azure-openai","--endpoint","https://mklab.openai.azure.com","--deployment","gpt-6.1-terra","--auth","azure-cli","--alias","terra","--default","chat"] parses; fields match
#[test] fn old_names_still_parse()        // add-node; edit-node x; delete-node x; list-nodes; show-node x; set-default x --task chat
#[test] fn show_node_is_optional()        // "show" and "show x"
#[test] fn remove_has_yes_flag()          // "remove x --yes" and "remove x -y"
#[test] fn discover_accepts_legacy_locally() // "discover --locally" sets local
#[test] fn auth_rejects_unknown_value()   // "--auth magic" is a parse error
#[test] fn key_is_not_a_flag()            // "add openai --key sk-123" is a parse error
#[test] fn legacy_top_level_discover_parses() // ["ailloy","discover","--all"]
```

Plus, in `commands/ai.rs`: `fn parse_set_pair(s: &str) -> Result<(String, String)>` with tests `"image.quality=high"` -> pair, `"a=b=c"` -> ("a","b=c"), `"nokey"` -> error containing `--set image.quality=high`.

- [ ] **Step 2: Run** `cargo test cli::` ; expect failures.
- [ ] **Step 3: Implement** the clap changes and handlers.
- [ ] **Step 4: Run** the gate. Then check by hand, in a scratch config (`XDG_CONFIG_HOME=$(mktemp -d)` on Linux; on macOS point `HOME` at a temp dir):
  - `cargo run -- ai config add ollama --model llama3` prints `✓ Added ollama/llama3`.
  - `cargo run -- ai config add azure-openai < /dev/null` exits non-zero naming `--endpoint` and `--deployment`.
  - `cargo run -- ai config remove ollama/llama3 < /dev/null` exits non-zero mentioning `--yes`; with `--yes` it removes.
  - `printf '1\n6\n\nllama3\n\n\n7\n' | cargo run -- ai config` is not interactive (stdin is a pipe), so it prints status and the hint line and does not consume the input.
  - `cargo run -- completion zsh` still succeeds.
- [ ] **Step 5: Commit** `feat!: classic add/edit/remove/list/show/default/discover config commands`.

### Task 9: Documentation and release notes

**Files:**
- Modify: `README.md` (lines near 309, 614, 650, 689-701 and the config section), `INSTALL.md`, `MIGRATION.md`, `CHANGELOG.md`, `CLAUDE.md`, `src/doc/ai-reference.md` (lines near 327-361, 513), `src/commands/skill.rs:98`, `examples/configure.rs` only if it mentions the dashboard

- [ ] **Step 1: Rewrite** the configuration sections around the three ways to configure (one command, guided, discover), using the spec's sketches as the examples. Replace every dashboard reference found by `grep -rniE "dashboard|ratatui|full-screen|TUI\b" README.md INSTALL.md MIGRATION.md CLAUDE.md src/doc src/commands/skill.rs`. Where node defaults were "edited in the dashboard's Defaults editor", document `edit <node> --set key=value` / `--unset key`.
- [ ] **Step 2: `CHANGELOG.md`**, under the existing unreleased 5.0.0 entry: Added (classic config commands; guided line prompts; `discover` command with `--subscription`/`--resource`/`--add-all`; public `config_tui::{add_node, edit_node, remove_node, set_default_node, discover, prompt_secret}` and their option types). Changed (`ailloy ai config`, `run_interactive_config`, `add_node_interactive`, `edit_node_interactive` now use line prompts; discovery no longer changes the az default subscription; editing a node's model/deployment renames it and carries defaults, fallbacks and the keychain key). Removed (the ratatui dashboard; `ratatui`, `crossterm` and `inquire` dependencies, as applicable). Fixed (double key handling on Windows terminals, by removal).
- [ ] **Step 3: `MIGRATION.md`**, 4.x to 5.0 section: dependents need no code change; what their users now see under `<tool> ai config`; how to offer `<tool> ai config add` with `AddNodeOptions` (short example setting `command_prefix`); the `config-tui` feature keeps its name and now pulls `colored` and `rpassword` only.
- [ ] **Step 4: `CLAUDE.md`**: update the architecture tree (remove `tui/`; add `prompt.rs`, `node_build.rs`, `node_actions.rs`, `config_flow.rs`; new `config_tui.rs` and `azure_discover.rs` descriptions), the Feature Flags section, and the "Interactive config TUI", "Discovery" and "Interactive prompts via inquire" bullets under Key Patterns.
- [ ] **Step 5: Verify.** `grep -rn $'\u2014' README.md INSTALL.md MIGRATION.md CHANGELOG.md CLAUDE.md src docs/superpowers/specs/2026-12-11-terminal-config-experience-design.md` returns nothing. `cargo run -- ai skill --reference | grep -i dashboard` returns nothing. Full gate passes.
- [ ] **Step 6: Commit** `docs: terminal-first configuration`.
