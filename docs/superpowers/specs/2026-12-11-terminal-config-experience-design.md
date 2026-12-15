# Terminal-first configuration experience: design

Date: 2026-12-11. Target release: 5.0.0 (already the version in `Cargo.toml`, unreleased).

## Intent

Configuring ailloy as a human must work in every terminal: bash, zsh, fish, PowerShell, cmd, over
SSH, and in scripts. Today the only interactive path is the full-screen ratatui dashboard in
`src/tui/`. It fails on Windows (each key press is handled twice, because the event loop in
`src/tui/mod.rs` does not filter out key-release events), and there is no way to add or edit a node
from a single command.

Kristofer's words: he does not like the dashboard, wants an easy way to configure a model without
it, suggests going back to classic commands for adding, editing and removing models, and likes the
guided experience, especially discovery through the logged-in Azure CLI.

## Goals

- Add, edit and remove a node with one command and no prompts.
- A guided mode that asks only for what was not passed as a flag.
- Discovery (Azure CLI, Ollama, local agents, environment keys) as a first-class command.
- Identical behavior in every shell and terminal.
- The nine dependent tools (stafett, pidge, mdeck, deemer, cosq, rigg, skiss, rusty-tmpl, heliac)
  compile and work without code changes.

## Non-goals

- No change to the config file format, `Config`/`AiNode` types, `Client`, providers, or any other
  library API outside the interactive layer.
- No new providers or auth methods (the in-progress `managed_identity` auth is included as an
  option because it already exists in the working tree).

## Anti-goals

- Anything that needs raw-mode key handling: arrow-key menus, Tab navigation, cursor movement.
- A prompt in a non-interactive context. A script must get an error, never a hang.
- Secrets as flag values (they land in shell history and process lists).

## Constraints

- Public signatures in `config_tui.rs` stay exactly as they are, in particular
  `run_interactive_config(&mut Config, &[&str]) -> Result<bool>`,
  `add_node_interactive(&mut Config) -> Result<Option<String>>` and
  `edit_node_interactive(&mut Config, &str) -> Result<()>`. Their behavior changes from dashboard
  to line prompts.
- The feature name `config-tui` stays (dependents name it in their `Cargo.toml`), even though it
  no longer pulls in a TUI.
- Existing subcommand names keep working.
- Project rules: no em-dashes, actionable error messages, `cargo clippy -- -D warnings`, tests for
  new logic, docs updated in the same change.

## Approaches

1. **Fix the key bug, keep the dashboard as the main path, add flags beside it.** Smallest change,
   but keeps two experiences and a full-screen UI that is fragile across terminals. Rejected: it
   does not address the dislike of the dashboard.
2. **Classic commands plus line prompts; dashboard kept behind `ailloy ai config tui`.** Works
   everywhere, keeps the dashboard for those who want it, at the cost of maintaining about 4,300
   lines and the `ratatui` dependency for an opt-in path.
3. **Classic commands plus line prompts; dashboard removed.** One experience, less code, fewer
   dependencies. **Chosen by Kristofer** ("Yes, remove it").

For prompts, arrow-key selection through `inquire` was considered and rejected: it depends on the
same raw-mode key events that caused the problem. Prompts are plain lines read from stdin.

## The design

### Prompt rule

Every prompt is a line of text answered with typed text and Enter. Choices are numbered lists.
Defaults are shown in parentheses and accepted with a bare Enter. Invalid input re-asks with a
one-line reason. End of input or Ctrl-C cancels without saving. Every prompt has a matching flag.

Interactive means stdin and stdout are both terminals. When not interactive, a missing required
value is an error that names each missing flag and shows an example command.

### Commands (`ailloy ai config ...`)

| Command | Behavior |
| --- | --- |
| (none) | Print the node table. Interactive: then a numbered menu (add, edit, remove, set default, discover, test, quit) that loops. Not interactive: then one line of hints with the commands. |
| `add [provider]` | Add a node from flags, prompts, or both. |
| `edit <node>` | With flags: apply them. Without flags, interactive: walk every field showing the current value, Enter keeps it. |
| `remove <node>` | Confirm, then remove. `--yes` skips the confirm; not interactive without `--yes` is an error. Clears defaults and fallbacks that pointed at the node, and says so. |
| `list` | Node table (today's `print_nodes_list`). |
| `show [node]` | One node, or the whole config when no node is given. |
| `default <capability> <node>` | Set the default node for a capability. |
| `discover` | Find nodes and add the ones the user picks. |
| `set-key`, `set`, `get`, `unset`, `reset`, `init-local` | Unchanged. |

Old names remain as hidden aliases: `add-node`, `edit-node`, `delete-node`, `list-nodes`,
`show-node`, `set-default --task`. The deprecated top-level `ailloy nodes ...` and
`ailloy discover` keep working and route to the same code.

### Flags for `add` and `edit`

`--model`, `--endpoint`, `--deployment`, `--api-version`, `--binary`, `--project`, `--location`,
`--auth <env|api-key|keychain|azure-cli|gcloud-cli|managed-identity>`, `--key-stdin`,
`--alias`, `--capability <cap>` (repeatable), `--default <cap>` (repeatable),
`--set <key>=<value>` (repeatable, node defaults validated through `params.rs`).
`edit` also takes `--unset <key>` and `--no-alias`. `add` takes `--force` to overwrite an existing
node id; without it an existing id is an error that suggests `edit`.

Which fields apply to which provider, which are required, the auth choices per provider, the
default capabilities, and the node id rule (`{provider}/{model|deployment|binary}`) are exactly
what `tui/forms.rs` encodes today (`build_fields`, `auth_options`, `NodeForm::to_node`). That logic
moves into a terminal-free module and is the single source for flags, prompts and validation. A
flag that does not apply to the chosen provider is an error.

### Secrets

When the auth choice needs a key (`api-key` or `keychain`): interactive prompts with hidden input;
`--key-stdin` reads one line from stdin for scripts. `env` needs no key and prints which variable
is read.

### Guided add (sketch)

```text
$ ailloy ai config add
Provider:
  1) openai            5) vertex-ai
  2) anthropic         6) ollama
  3) azure-openai      7) local-agent
  4) microsoft-foundry 8) typesafe
Choose [1-8]: 3

Find your deployments with the Azure CLI? [Y/n]: n
Endpoint: https://mklab.openai.azure.com
Deployment: gpt-6.1-terra
Auth:
  1) azure-cli (use your az login)
  2) keychain (store an API key in the OS keychain)
  3) api-key (store in the config file)
  4) managed-identity
Choose [1-4] (1):
Capabilities [chat]:
Alias (optional): terra
Make it the default for chat? [Y/n]:

✓ Added azure-openai/gpt-6.1-terra (alias: terra)
  Test it: ailloy ai test
```

The discovery offer appears for Azure OpenAI and Microsoft Foundry (az CLI) and Ollama (model
list). Capabilities are entered as a comma-separated list, defaulting to the provider's usual set.
"Make it the default" is offered for each capability of the node that has no default yet.

### Discover (sketch)

```text
$ ailloy ai config discover
Use the Azure CLI (az) to list your resources? [Y/n]: y
Subscription:
  1) MKLab Production
  2) MKLab Dev
Choose [1-2]: 1

Found 4 deployments on mklabaifndr:
  1) gpt-6.1-terra      chat
  2) gpt-6.1-sol        chat
  3) gpt-image-2.5      image
  4) text-embedding-4   embedding     (already configured)
Add which? (e.g. 1,3 or all, Enter for none): 1,3

✓ Added microsoft-foundry/gpt-6.1-terra
✓ Added microsoft-foundry/gpt-image-2.5
Default for chat is not set. Use gpt-6.1-terra? [Y/n]:
```

Sources: `--azure`, `--local` (agents and Ollama), `--env` (API keys in the environment); no flag
means all. The az consent stays in the global config's `consents` map, asked once. Discovered Azure
and Foundry nodes get `azure-cli` auth. Already-configured nodes are shown but never overwritten.
`discover` is interactive only; not interactive, it lists what it found and exits without changes
(`--add-all` adds everything new, for scripts).

### Library entry points

- `run_interactive_config`: node table plus the menu loop when interactive, status otherwise.
  Keeps operating on the global config and returning `false`.
- `add_node_interactive`: the guided add. Returns the saved id, or `None` on cancel.
- `edit_node_interactive`: the guided edit.

When not interactive, the add and edit functions return an error that points to the flag form.

### Removal

Delete `src/tui/` and the `ratatui` dependency. `crossterm` stays only if hidden input needs it.
Reusable logic is kept by moving it: node building and validation (`forms.rs`), node actions
(`actions.rs`), the az discovery sequence (`tui/mod.rs`), and their tests. Update `README.md`,
`INSTALL.md`, `MIGRATION.md`, `CHANGELOG.md`, `CLAUDE.md`, `src/doc/ai-reference.md` and the skill
text in `src/commands/skill.rs`.

## Left to the builder

- Module layout for the prompt helper, the node-building logic and the command handlers.
- How hidden input is read (keeping `inquire::Password` in the CLI, or a no-echo read in the
  library so dependents get it too), as long as it follows the prompt rule.
- Exact wording of prompts, hints and errors.
- Making prompts testable (read and write through injected handles, so guided flows are tested
  with scripted input).
- The connectivity test behind the menu's "test" entry reuses the existing test code.

## Calls made after review (Claude's, not yet confirmed by Kristofer)

- **Discovery scope.** Interactive: ask for the subscription (the current `az` default is the
  default answer), then the resource when there is more than one, then list that resource's
  deployments. Both resource kinds (OpenAI and AIServices) are covered. Flags `--subscription` and
  `--resource` answer those prompts. Not interactive: only the given or current default
  subscription, every resource in it. Discovery never changes the user's `az` default subscription
  (pass the subscription per call instead of `az account set`). Not interactive with no recorded az
  consent: skip Azure and say how to grant it.
- **Legacy remove.** `remove` is the new command and confirms. The old `delete-node` and
  `nodes remove` keep deleting immediately, so existing scripts do not break.
- **Legacy `ailloy discover`.** Revived as a route to `ai config discover`, accepting the old
  `--locally` and `--all` flags as hidden aliases.
- **Editing the field the id comes from.** `edit <node> --model X` (or deployment, binary) renames
  the node: the new id replaces the old one, and defaults, fallbacks and the keychain secret are
  carried across. The output states the rename. If the new id already exists, it is an error.

## Dependent tools: public API (decided by Kristofer: "Make it public API")

All nine dependents call only `run_interactive_config`, behind their own `<tool> ai config`. With
no code changes they get the guided menu. So that they can later offer
`<tool> ai config add ...` themselves, the flag-driven add, edit, remove, default and discover
logic is public library API under the `config-tui` feature, with no dependency on clap.

Shape (Claude's call, details left to the builder):

- Plain option structs (for example `AddNodeOptions`, `EditNodeOptions`, `DiscoverOptions`), marked
  `#[non_exhaustive]` with `Default` and builder-style setters, so fields can be added later
  without a breaking change.
- One function per command taking `&mut Config` plus the options, doing prompts for whatever is
  missing when interactive, and returning what was changed (for example the node id). The ailloy
  CLI is a thin clap layer that fills these structs and calls the same functions.
- Hints printed by the library take the command prefix from the caller where an entry point has
  one, and fall back to `ailloy ai config` in the three existing fixed-signature functions.
- This is additive: nothing existing is renamed or removed from the public API except the private
  `tui` module (already `pub(crate)`).
