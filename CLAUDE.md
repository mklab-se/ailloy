# ailloy

Vendor-flexible AI integration for Rust tools, with an optional CLI.

## Commands

```bash
cargo build                              # Build all targets
cargo build --no-default-features --lib  # Build library only
cargo test                               # Run all tests
cargo clippy -- -D warnings              # Lint (CI-enforced)
cargo fmt --all -- --check               # Format check (CI-enforced)
cargo run -- --help                      # Run the CLI
```

## Architecture

Single crate with feature-flagged CLI, similar to how `clap` separates derive features:

```
src/
  lib.rs              # Public library API: always compiled
  config.rs           # Config types (AiNode, Capability (incl. Eval), Auth, ProviderKind (incl.
                      #   TypeSafe), Config, default_eval_node,
                      #   EmbeddingMetadata), load/save, local config merge, node CRUD,
                      #   alias resolution, capability filtering, ALL_CAPABILITIES constant,
                      #   Azure AI Search vectorizer export, programmatic config API
                      #   (AiNode::new, ensure_node, upsert_node, set_default_for),
                      #   keychain helpers (keychain_secret, set_keychain_secret,
                      #   delete_keychain_secret, gated on "keychain" feature)
  config_tui.rs       # Public config entry points (requires "config-tui" feature): consent
                      #   helpers, enable/disable/is_ai_active, status/node printing, test chat,
                      #   reset; run_interactive_config (menu), add_node/edit_node/remove_node/
                      #   set_default_node/discover/prompt_secret + the *_interactive wrappers.
                      #   The name predates 5.0, there is no TUI
  config_flow.rs      # The flows behind those (private): option structs, add/edit/remove/default/
                      #   discover/menu over a Prompter and a Store (config file + keychain; tests
                      #   use an in-memory one)
  node_build.rs       # Per-provider rules (private): field_rules, auth_choices, AuthChoice,
                      #   NodeDraft -> (id, AiNode); the one place to change when a provider
                      #   gains a field or auth method
  node_actions.rs     # Config mutations (private): upsert/delete/replace node, keeping defaults
                      #   and fallbacks pointing right
  prompt.rs           # Prompter (private): line-based questions, scriptable in tests
  program.rs          # Finds external programs (.cmd scripts on Windows) (private)
  azure_discover.rs   # Azure CLI wrappers (requires "config-tui" feature):
                      #   list subscriptions, resources, deployments via `az` CLI (the *_in
                      #   variants take a subscription), node_for_deployment
  types.rs            # Message, MessageContent (Text/Parts, untagged), ContentPart
                      #   (Text/Image/File), Role, ChatResponse, ChatOptions (incl.
                      #   response_format), ResponseFormat (JsonObject/JsonSchema +
                      #   per-provider request values), StreamEvent, ChatStream,
                      #   ImageResponse, ImageOptions (incl. output_format/compression/
                      #   n/background/moderation/input_fidelity/reference_images/mask),
                      #   VideoOptions, VideoJob, VideoJobStatus, VideoResponse, ProgressFn,
                      #   EmbedResponse, EmbedOptions, Task, Usage, sampling-rejection detection
  params.rs           # Static per-capability parameter registry (no feature gate): ParamDef/
                      #   ParamKind, PARAMS table, params_for()/validate_value()/lookup(); single
                      #   source of truth for node_defaults keys, used by Client defaults
                      #   resolution and `ai config --set`
  error.rs            # ClientError enum (thiserror): Http, Api, Json, NotConfigured,
                      #   BinaryNotFound, NodeNotFound, Unsupported, Other
  client.rs           # Provider trait, Client struct, ClientBuilder, create_provider_from_node(),
                      #   node-defaults resolution (explicit options > node defaults > provider
                      #   defaults) for image/video/chat/embed request construction
  conversation.rs     # ChatHistory trait, InMemoryHistory, Conversation
  blocking.rs         # Sync client wrapper (internal tokio current-thread runtime)
  discover.rs         # Discovery library API: discover_env_keys(), discover_local(),
                      #   discover_ollama(), DiscoveredNode struct
  openai.rs           # OpenAI client: chat, stream (SSE), image gen (via openai_images), embedding
  mai_images.rs       # MAI-Image-2.x request builders (private): Foundry deployments named
                      #   *MAI-Image* go to /mai/v1/images/{generations,edits} (not /openai/v1/),
                      #   width/height ints, PNG only, one image per request (n = N calls),
                      #   `image` multipart fields; validate() rejects gpt-image-only params
  openai_images.rs    # Shared OpenAI-family image request/response builder (private): JSON
                      #   generations body vs multipart edits form, per-flavor (GptImage/DallE/
                      #   AzureGptImage) validation; consumed by openai.rs, azure.rs, foundry.rs
  eval.rs             # Public eval types: Question (YesNo/Choice/Score/Box), Answer (incl.
                      #   Box + BoundingBox), Calibration, EvalResponse, EvalImage (PNG/JPEG,
                      #   generated or caller-chosen reference), EvalOptions (images,
                      #   long_context), validation, TypeSafe-compatible confidence math
  typesafe.rs         # TypeSafe System One client (Jev) plus the shared System One code
                      #   (Vendor, SystemOneCall, evaluate_systemone) that foundry.rs also uses
                      #   for Microsoft-Decision: POST /v1/systemone, YesNo maps to noul,
                      #   Box maps to box, images as base64 `assets` + TypeSafe-Danger-Zone-Images
                      #   header, long context via TypeSafe-Danger-Zone-Long-Context header,
                      #   validate_images (280-1568 px, 16 MiB, referenced), 120 s timeout,
                      #   429/529 retries, three error-body shapes, request id in errors
  anthropic.rs        # Anthropic client: chat, stream (SSE), prompted JSON output
  azure.rs            # Azure OpenAI client: chat, stream (SSE), image gen (openai_images),
                      #   video jobs (video_jobs), embedding; defaults to unified /openai/v1/
                      #   surface, dated api-version = legacy
  foundry.rs          # Microsoft Foundry client: chat, stream (SSE), image gen (gpt-image-2
                      #   via openai_images, MAI-Image via mai_images), video jobs (video_jobs),
                      #   embedding, eval on Microsoft-Decision deployments (POST
                      #   /providers/microsoft/v1/systemone via typesafe::evaluate_systemone;
                      #   no box, no long context); defaults to unified /openai/v1/ surface,
                      #   dated api-version = legacy
  video_jobs.rs       # Shared Azure/Foundry video (sora-2) request logic (private): OpenAI-style
                      #   Videos API (POST/GET/DELETE /openai/v1/videos[/{id}][/content]); no
                      #   ?api-version on v1 surface, appended only for dated nodes;
                      #   create/get/download/delete wire types; '+'-joined multi-id for --variants
  vertex.rs           # Vertex AI client: Gemini chat/stream, Imagen, embedding
  ollama.rs           # Ollama client: chat, stream (NDJSON), embedding
  local_agent.rs      # Local CLI agent (claude, codex, copilot): chat, stream (line-buffered)
  retirement.rs       # Static model retirement table + retirement_warning() for
                      #   `ailloy ai status` warnings
  pricing.rs          # Cost estimates (no feature gate): static prefix-matched list-price
                      #   table (BUILTIN_PRICES, Azure Global Standard USD), per-node overrides
                      #   via *.price_* node defaults, price_for_node()/builtin_price(),
                      #   Price::cost_of(&Usage)/cost_of_seconds(), CostTracker, format_usd()
  main.rs             # CLI entry point (requires "cli" feature)
  cli.rs              # Clap CLI definitions (requires "cli" feature)
  banner.rs           # ASCII art logo (requires "cli" feature)
  update.rs           # Background update checker via crates.io (requires "cli" feature)
  commands/
    mod.rs            # Command module exports
    ai.rs             # `ailloy ai`: unified AI management dispatcher, backward-compat
                      #   handlers, `set-key` (keychain), `test --all` (ping all nodes)
    chat.rs           # `ailloy chat`: chat, streaming, image/video/SVG gen via -o routing,
                      #   interactive, stdin, --attach
    image.rs          # `ailloy image`: image generation (full gpt-image param surface,
                      #   --ref/--mask edits routing, --variants), direct and interactive modes
    video.rs          # `ailloy video`: video generation (sora-2 jobs), progress spinner,
                      #   --size/--seconds/--variants, variant file naming
    embed.rs          # `ailloy embed`: embedding generation, metadata, Azure vectorizer export
    eval.rs           # `ailloy eval`: typed eval with gates, questions file, exit codes 0/1/2/3/4
    config_cmd.rs     # Non-interactive config commands: `show/set/get/unset`
    skill.rs          # `ailloy ai skill`: skill setup guide, emit skill markdown, reference docs
    completion.rs     # `ailloy completion`: shell completions
    util.rs           # Shared CLI utilities: Spinner, ThinkFilter, file_hyperlink
  doc/
    ai-reference.md   # Full CLI reference documentation, embedded via include_str!
examples/
  chat.rs             # Library quickstart: chat + structured JSON output
  configure.rs        # Programmatic config for dependent tools (ensure_node, node_defaults,
                      #   keychain)
  eval.sh             # LLM-as-judge integration-test pattern with `ailloy eval`
```

## Feature Flags

- `default = ["cli", "keychain"]`: CLI binary, all CLI dependencies, and OS keychain support
- `cli`: enables `config-tui`, clap, clap_complete, tracing-subscriber, semver, and tokio runtime features
- `keychain`: OS keychain storage for API keys via the `keyring` crate (service `ailloy`, account = node ID); without it, `Auth::Keychain` nodes fail with an actionable error
- `config-tui`: node configuration (menu, add, edit, remove, discover), status display, enable/disable (colored, rpassword); consumer projects use this without pulling in clap. Named after the dashboard it held before 5.0
- Library users (pure): `ailloy = { version = "5.0", default-features = false }`
- Library users (with node configuration): `ailloy = { version = "5.0", default-features = false, features = ["config-tui"] }`
- Library users needing keychain auth: add `"keychain"` to `features`
- CLI users: `cargo install ailloy` (uses default features)

## Key Patterns

- Feature-flagged single crate: library code always compiles, CLI code gated behind `cli` feature via `required-features` on `[[bin]]`
- **AI Nodes**: atomic config units representing a specific model from a specific provider with connection details and capability tags; node IDs follow `{provider}/{model|deployment|binary}` pattern with optional `alias` for shorthand
- **Provider trait** (`client.rs`): unified `async_trait` with default methods returning `Unsupported`: `name()`, `chat()`, `chat_stream()`, `generate_image()`/`generate_images()`, `embed()`, `evaluate()`/`evaluate_with()` (default `Unsupported`: eval needs a decision model), `generate_video()`/`create_video_job()`/`get_video_job()`/`download_video()`/`delete_video_job()`
- **Client** wraps `Box<dyn Provider>`, constructed via `from_config()`, `with_node()`, `for_capability()`, `from_node()`, `builder()`, or direct constructors (`Client::openai()`, `Client::anthropic()`, etc.)
- **Streaming**: SSE parsing for OpenAI/Anthropic/Azure/Vertex via `futures_util::stream::unfold`, NDJSON for Ollama, line-buffered for local agents
- **Config**: `nodes` map of `AiNode` structs; `defaults` map routes capability names (chat, image, video, embedding) to node IDs; `Auth` enum supports `env`, `api_key`, `keychain`, `azure_cli`, `gcloud_cli`; all config maps use `BTreeMap` for deterministic serialization
- **Programmatic config API**: dependent tools build nodes with `AiNode::new(provider)` and install them via `Config::ensure_node` (never overwrites existing user config), `Config::upsert_node`, and `Config::set_default_for`; secrets go through `ailloy::config::{keychain_secret, set_keychain_secret, delete_keychain_secret}` (see `examples/configure.rs`)
- **Azure/Foundry endpoint rule**: no `api_version` on the node (the default) → unified `/openai/v1/` surface, model field = deployment name; explicit `api_version` in config → legacy dated endpoints (`/openai/deployments/...` for Azure, `/models/...` for Foundry). `AzureOpenAiClient::new`/`FoundryClient::new` build v1 clients; `with_api_version` builds legacy ones; `Client::azure`/`Client::foundry` take `Option<String>` api_version
- **Structured output**: `ChatOptions.response_format` (`ResponseFormat::JsonObject` / `JsonSchema`, builder `.json()` / `.json_schema(name, schema)`); native on OpenAI-family/Ollama (`response_format`/`format`) and Vertex (`response_mime_type`/`response_schema`), prompted JSON on Anthropic
- **Multimodal messages**: `Message.content` is `MessageContent`, `#[serde(untagged)]` over `Text(String)` / `Parts(Vec<ContentPart>)`: a plain-text message still serializes as a bare string, byte-identical to pre-2.0 histories; only attachment-bearing messages serialize to the tagged-array shape. `Message::user_with_attachments(text, &[PathBuf])` infers media type from extension (images/PDF/text); `.text()`/`.as_text()`/`.has_attachments()` read content without matching. Per-provider mapping: OpenAI-family → content-part arrays, Anthropic → image/document blocks, Vertex → `inline_data` parts, Ollama → `images` array (text files inlined into the prompt), local agents → `Unsupported`
- **Image generation**: `ImageOptions` carries the full gpt-image parameter surface (`output_format`, `compression`, `n`, `background`, `moderation`, `input_fidelity`, `reference_images`, `mask`) validated client-side with actionable errors; non-empty `reference_images` switches the request from JSON `images/generations` to multipart `images/edits` (shared builder in `openai_images.rs`, used by `openai.rs`/`azure.rs`/`foundry.rs`). `Provider::generate_images` returns `Vec<ImageResponse>`; `generate_image`/`generate_image_with` are default-method wrappers around it (the latter `#[deprecated]`)
- **Failover** (`client.rs`): `Client` holds its node plus `fallbacks: Vec<Client>` built from
  `Config::fallbacks` (`fallback_nodes_for(cap)`, never `embedding`) by `for_capability`/
  `for_capability_in`/`from_config`; `with_node` never fails over. Every request method is a thin
  wrapper over `failover(|c| c.<method>_here(..))`. Moves on for `QuotaExhausted`, `Auth`,
  `RateLimited`, `Unavailable`, `Network` (via `error_kind`) and `ClientError::Unsupported`; benches
  a node for the client's life on `QuotaExhausted`/`Auth`; unbuildable fallback nodes (missing key)
  count as `NotConfigured` failures. Reports via `on_failover` hook (else `tracing::warn!`),
  `served_node()`; the all-failed error keeps the last error as source. `create_video_job`,
  `get/download/delete_video_job` and `embed*` don't fail over. CLI: only `ailloy eval` uses it
  (chat/image/video commands build providers directly).
- **Eval capability**: `Capability::Eval` (config key `eval`) with typed `Question`s (YesNo/Choice/Score/Box) answered with probabilities and a confidence. Only decision models answer eval: `typesafe` nodes (Jev) and `microsoft-foundry` nodes on a Microsoft-Decision deployment (`ProviderKind::supports_task("eval")` is true only for those two); both go through the shared System One code in `typesafe.rs` and batch every question in one request. Chat emulation was removed in 4.0 (`Calibration::SelfReported` and `EvalResponse::rationale` remain in the public API but no built-in backend sets them). Images and long context travel in `EvalOptions` through `Client::eval_with` → `Provider::evaluate_with`. An `EvalImage` is placed by writing its reference string in the state/instructions/criteria; the CLI's `--attach` puts refs under `image`/`images` in the state. Box and long context are TypeSafe-only (Microsoft-Decision rejects them before sending; it sends images without TypeSafe's opt-in header or size limits). `Client::eval_with` fills `long_context` from the node default `eval.long_context` when unset. Routing: `--node`, else `defaults.eval`; `Config::default_eval_node()` errors when unset (no chat fallback). `Capability`, `ProviderKind`, `Task`, `Question`, `Answer`, `Calibration` and `EvalResponse` are `#[non_exhaustive]` (build responses with `EvalResponse::new`; `EvalResponse`/`Usage` derive `Serialize`). `ailloy eval --questions` keeps the file's order
- **Video generation**: `Capability::Video`/`Task::VideoGeneration` (config key `video`), implemented only for Azure OpenAI and Microsoft Foundry via the shared OpenAI-style Videos API in `video_jobs.rs` (`POST/GET/DELETE {base}/openai/v1/videos[/{id}][/content]`; the legacy `.../video/generations/jobs` surface is a 404 on current Foundry resources). Follows the same v1-vs-dated endpoint rule as chat/images: no `api_version` on the node → v1 surface with **no** `?api-version`; explicit `api_version` → append `?api-version={v}`. Create body is `{model, prompt, size:"WxH" (default 720x1280), seconds:"<string>" (default "4")}`. `seconds` is a wire **string**; sizes/durations are model-dependent (commonly 4/8/12s). The Videos API has no multi-variant field, so `--variants`/`opts.variants > 1` issues N create POSTs and returns one `VideoJob` whose `id` is the per-video ids joined with `+`; `get`/`delete` split on `+` and fan out, aggregating status (all completed → Succeeded; any failed → Failed with that video's error; else Running/Queued). `Provider::generate_video` (default method) creates a job, polls `get_video_job` (2s→10s backoff, 15-min timeout), and downloads every generation via `download_video`; video/content artifacts expire ~24h after completion; other providers return `Unsupported`
- **Node-level default parameters**: `AiNode.node_defaults` (`defaults:` map under a node in YAML, `BTreeMap<String, String>`) holds dotted keys (`image.quality`, `video.seconds`, `chat.temperature`, `embedding.dimensions`, ...) defined in `params.rs`. Resolution order applied in the `Client` construction path (so library consumers get it for free): explicit call options > node defaults > provider defaults; explicit `*Options` structs passed to `*_with` calls are never mutated by this; merging happens where the client already knows its node
- **Parameter registry** (`params.rs`): static `PARAMS: &[ParamDef]` table is the single source of truth for recognized `node_defaults` keys: key, capability, value shape (`ParamKind::Enum`/`UInt`/`Float`/`Size`), provider applicability, informational default. `params_for(provider, caps)` filters what's editable for a given node; `validate_value()`/`lookup()` back both request-time resolution and `ai config add|edit --set`
- **Sampling guard**: all HTTP providers retry once without `temperature` when the model rejects sampling params (in both `chat` and `chat_stream`) (`is_sampling_rejection` in types.rs), covering gpt-5.x/o-series, newest Claude, Gemini 3
- **Cost estimates**: `pricing.rs` turns `Usage` into estimated USD. Node `defaults:` keys
  `chat.price_input`/`chat.price_output`/`image.price_*`/`embedding.price_input`/
  `video.price_second` (registered in `params.rs`, never sent to providers) override the built-in
  list-price table field by field; Ollama is free, local agents unpriced. The CLI prints
  `usage_line()`/`video_cost_line()` (in `commands/util.rs`) after each call and keeps a
  `CostTracker` in interactive chat (`/cost`, total on exit). Update `BUILTIN_PRICES` when prices
  change (source: Azure Retail Prices API, `prices.azure.com`)
- **Model retirements**: static prefix table in `retirement.rs`; `ailloy ai status` warns on configured models with scheduled/past retirement dates and suggests replacements
- **Configuration commands**: `ailloy ai config add|edit|remove|list|show|default|discover`, and a numbered menu for bare `ailloy ai config`. Everything is a flag first; on a terminal the rest is asked for as plain lines (never raw mode or key events, which broke in PowerShell), elsewhere a missing value is an error naming the flag. `add` with everything required asks nothing. Flows work on a copy of the config and save once everything checked out. API keys come from a hidden prompt or `--key-stdin`, never a flag value. The clap layer (`cli.rs`, `commands/ai.rs`) only fills `AddNodeOptions`/`EditNodeOptions`/`DiscoverOptions`, so dependent tools can offer the same
- **Discovery**: `discover.rs` library provides `discover_env_keys()`, `discover_local()`, `discover_ollama()` returning data only; Azure/Foundry discovery is in `azure_discover.rs` (library level, gated on `config-tui`), driven by `config_flow::discover_with` and the guided add, after the user's consent
- **Local config**: the closest `.ailloy.yaml` in current or parent directories replaces the global config; with `extends: global` it is merged over it instead (nodes/defaults merge). Consents are always global-only
- **CLI tool consent**: `consents` map in config tracks user permission for external tools (`azure-cli`, `gcloud-cli`); security decisions use global config only (not overridable by local `.ailloy.yaml`)
- **Azure auto-discovery**: `azure_discover.rs` wraps `az` CLI for subscription/resource/deployment listing; discovers both `kind=='OpenAI'` and `kind=='AIServices'` resources; `ailloy ai config discover` and the guided add use it when the user consents, and never run `az account set`
- **Blocking wrapper**: `blocking::Client` with internal `tokio::runtime::Builder::new_current_thread()`, mirrors async Client API
- **Conversation**: `Conversation` struct with pluggable `ChatHistory` trait and `InMemoryHistory` default
- CLI built with `clap` derive macros + `clap_complete` for shell completions
- Default command pre-parsing: `ailloy "msg"` → `ailloy chat "msg"`
- Stdin detection: auto-reads piped input via `io::stdin().is_terminal()`
- Output routing: `-o image.png` → image generation, `-o file.svg` → SVG via chat, other → file save
- Async runtime: `tokio`
- Logging: `tracing` + `tracing-subscriber` (CLI only) with `-v`/`-vv` verbosity levels
- Colored output via `colored` crate (respects `--no-color`)
- Error handling: `anyhow` for CLI commands, `thiserror` for `ClientError` in library code. **All error messages must be actionable**: tell the user what went wrong, what resource/config is involved, and what to do next (e.g. "run 'az login'", "run 'ailloy config'"). Never show raw API errors like "Resource not found" without context.
- Config: `~/.config/ailloy/config.yaml` (via `dirs::config_dir()`)
- Update checker: background task, cached at `~/.cache/ailloy/`, skip with `AILLOY_NO_UPDATE_CHECK=1`
- Environment variable support: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` as fallback for providers; `TYPESAFE_API_KEY` for the TypeSafe eval provider

## Releasing

Releases go through the `/release` skill (`.claude/skills/release/`) → tag push → `release.yml`.
The skill updates the toolchain and dependencies first, runs the CI gates, bumps the version,
updates the changelog, then commits, pushes, tags `vX.Y.Z`, and watches the workflow.
`release.yml` builds [auditable](https://github.com/rust-secure-code/cargo-auditable) binaries
(Linux, macOS Intel+ARM, Windows) with a CycloneDX SBOM per target, creates a GitHub Release,
updates the Homebrew tap (`mklab-se/homebrew-tap`), and publishes to crates.io.

**Required GitHub secrets:**
- `CARGO_REGISTRY_TOKEN` (in `crates-io` environment)
- `HOMEBREW_TAP_TOKEN` (GitHub PAT with repo scope for `mklab-se/homebrew-tap`)

## Code Style

- Edition 2024, MSRV 1.89
- `cargo clippy` with `-D warnings` (zero warnings policy)
- `cargo fmt` enforced in CI
- Building from source on Windows needs NASM and CMake on `PATH`: `aws-lc-rs` (reqwest's TLS crypto
  backend) compiles optimized assembly routines at build time. macOS and Linux need nothing extra.
  The release workflow's Windows leg installs NASM via `ilammy/setup-nasm@v1`; CMake and MSVC are
  already on the `windows-latest` image.

## Writing style

- **No em-dashes (U+2014) anywhere:** docs, CHANGELOG, code comments, doc comments, CLI help text,
  error messages, test strings and commit messages. Use a comma; otherwise a colon, parentheses or a
  new sentence. CI (`No em-dashes` step in `ci.yml`) fails the build if one appears. Rust code that
  genuinely needs the character at runtime writes the escape `\u{2014}`, never the literal.

## Dependency Policy

We keep this tool's dependencies at their latest compatible versions, not just the versions that
happen to still compile. Staying current is the default, not something we get to eventually.
Letting dependencies drift is how technical debt accumulates unnoticed until a security advisory or
a forced breaking upgrade makes it urgent. When a newer major is available and there's no concrete,
documented reason not to take it (see any `# Stays on ...` comments in `Cargo.toml` for the current
exceptions and why), take it during the next maintenance round rather than deferring it. The
cross-repo `maintaining-rust-tools` skill drives this for the whole fleet (ailloy + cosq + deemer +
mdeck + pidge + rigg + rusty-tmpl).

## Quality Requirements

### Testing
- **Always run the full test suite before declaring work complete:** `cargo test`
- **Always run the full CI check before pushing:** `cargo fmt --all -- --check && cargo clippy -- -D warnings && cargo test`
- Write unit tests for all new functionality, aiming for high code coverage
- Test edge cases and error paths, not just the happy path
- For code that interacts with external services (OpenAI, Ollama), test parsing/logic locally with mock data

### Documentation
- **Before pushing or releasing, review all documentation for accuracy:**
  - `README.md`: features, quick start, badges
  - `INSTALL.md`: installation methods, shell completions
  - `CHANGELOG.md`: new entries for every user-visible change
  - `CLAUDE.md`: architecture, commands, patterns
- When adding new commands, flags, or provider types, update all relevant docs in the same commit
- `CHANGELOG.md` must be updated for every release with a dated entry following Keep a Changelog format
