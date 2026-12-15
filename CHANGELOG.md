# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [5.0.1] - 2026-12-15

### Fixed

- Moving a node away from the OS keychain (`ailloy ai config edit` or `add --force`) says that its
  API key is still there, and moving it back says that the stored key is used again
- Nodes whose local agent has a path of its own, like `/opt/claude`, can be edited. `--binary` takes
  such a path too, for `claude`, `codex` and `copilot`, also with `.exe` or `.cmd` on Windows
- `ailloy ai config add` and `edit` refuse a `--set` parameter that has no effect on the node,
  instead of storing it, and list the ones that do
- `ailloy ai config discover` skips an Azure resource it cannot list and shows the others
- The config file is replaced in one step, so a crash while saving no longer damages it

## [5.0.0] - 2026-12-15

### Breaking changes

- `Auth` and `AzureAuth` are now `#[non_exhaustive]` and have a new variant each
  (`Auth::ManagedIdentity`, `AzureAuth::ManagedIdentity`): a `match` on them outside the crate needs
  a wildcard arm. Future auth methods will no longer be breaking
- The full-screen configuration dashboard is gone. `ailloy ai config` and the library's
  `run_interactive_config`, `add_node_interactive` and `edit_node_interactive` (same signatures)
  ask plain questions line by line instead, so tools that embed them need no code change

### Added

- Managed identity for Azure OpenAI and Microsoft Foundry nodes: `auth: { managed_identity: true }`
  gets tokens from the Azure resource the process runs on (Container Apps, App Service and
  Functions through `IDENTITY_ENDPOINT`, VMs through the Instance Metadata Service), with a
  user-assigned identity picked by `AZURE_CLIENT_ID`. Tokens are cached until five minutes before
  they expire. `ailloy ai config` offers it for Azure nodes; `ailloy::managed_identity::token`
  is public
- Configure nodes with plain commands: `ailloy ai config add`, `edit`, `remove`, `list`, `show`,
  `default`. Everything can be given as flags, with no questions asked; on a terminal the rest is
  asked for, and in a script a missing value is an error naming the flag. API keys are piped in
  with `--key-stdin`. The old names (`add-node`, `edit-node`, ...) still work
- `ailloy ai config discover`: lists Azure OpenAI and Microsoft Foundry deployments (through the
  Azure CLI's login), Ollama models, local agents and API keys in the environment, and adds the
  ones you pick. `--azure`, `--local`, `--env`, `--subscription` and `--resource` narrow it,
  `--add-all` is for scripts
- The same as library API for tools that embed ailloy, in `config_tui`: `add_node`, `edit_node`,
  `remove_node`, `set_default_node`, `discover` and `prompt_secret`, with `AddNodeOptions`,
  `EditNodeOptions`, `DiscoverOptions` and `AuthChoice`. `azure_discover` gained
  `list_openai_resources_in`, `list_foundry_resources_in`, `list_deployments_in` and
  `node_for_deployment`
- Completion from your configured nodes is documented for PowerShell

### Changed

- Changing a node's model, deployment or agent carries its defaults, fallbacks and keychain key to
  the new node ID; the dashboard dropped them
- Discovery no longer changes the Azure CLI's current subscription
- Setting a default checks that the node has the capability (`ailloy ai config default` and the old
  `set-default`)
- `ailloy ai config show` takes an optional node, and shows its default parameters

### Removed

- The `ratatui`, `crossterm` and `inquire` dependencies, replaced by `rpassword` for typing API
  keys unseen

### Fixed

- Configuring in PowerShell and cmd on Windows, where the dashboard took every key press twice
- The Azure and Google Cloud CLIs are found on Windows, where they are `.cmd` scripts
- Discovered Microsoft Foundry nodes use the deployment's name instead of the model's, which broke
  when the two differed. MAI-Image and Microsoft-Decision deployments get the right capability
- `ailloy ai test` works with nodes that keep their key in the OS keychain

## [4.0.0] - 2026-12-07

### Breaking changes

- Minimum supported Rust version is now 1.89 (was 1.88), which lets the last held-back
  dependencies (`aes`, `uuid`) move to their latest releases
- `Config` has a new public field, `fallbacks`; code building `Config` with a struct literal adds
  `fallbacks: BTreeMap::new()` (or uses `Config::default()`)
- Errors from decision models (TypeSafe, Microsoft-Decision) are now `ProviderError`s classified
  from the response body (so out-of-credit wording is recognised) instead of `ClientError::Api`;
  use `ailloy::error_kind` to classify them. Requests Microsoft-Decision can't serve (box, long
  context) fail with `ClientError::Unsupported`

- Eval needs a decision model. Chat nodes (OpenAI, Anthropic, Azure OpenAI, Foundry chat, Vertex,
  Ollama) no longer answer eval: `Provider::evaluate` and `Provider::evaluate_with` default to
  `ClientError::Unsupported` ("eval needs a decision model"), and
  `ProviderKind::supports_task("eval")` is true only for `typesafe` and `microsoft-foundry`.
  Custom providers that relied on the chat default must override `evaluate_with` to answer eval
- `defaults.eval` no longer falls back to the default chat node: `Config::default_eval_node()`
  (and `ailloy eval` without `--node`) errors when it is unset, pointing at `ailloy ai config`
- `Calibration::SelfReported` and `EvalResponse::rationale` stay in the API but no built-in
  backend produces them any more. See `MIGRATION.md`

### Added

- Microsoft-Decision on Microsoft Foundry: a `microsoft-foundry` node whose `model` is a
  Microsoft-Decision deployment (for example `Decision-1.1`) answers eval at
  `{endpoint}/providers/microsoft/v1/systemone` with the node's usual Azure auth (`az` CLI token
  or API key). Same System One wire format and measured probabilities as TypeSafe Jev; images
  work without an opt-in header or TypeSafe's size limits. Box questions and long context are
  TypeSafe-only and are rejected before sending
- Failover: `fallbacks.<capability>` in the config (a separate key, so older ailloy versions sharing
  the file keep reading it) lists nodes tried in order when a node is out of credits, refuses the
  credentials or has none, is rate limited or unavailable after retries, can't be reached, or can't
  serve the request. Chat, image, video and eval through `Client::for_capability` /
  `Client::from_config`, and `ailloy eval` without `--node`; never embeddings, never an explicit
  node. Nodes out of credits or refusing credentials are skipped for the rest of the client's
  life. `Client::on_failover`, `Client::served_node` and `Client::node_ids` (also on the blocking
  client), `FailoverNotice`/`FailedNode`, `Config::fallback_nodes_for`/`set_fallbacks_for`/
  `remove_from_fallbacks`, `Client::for_capability_in`. `ailloy ai config set|get|unset
  fallbacks.<cap>`; `ailloy ai status` shows the order. The eval cost line prices the node that
  answered

### Removed

- Chat emulation of eval (one structured-output chat call per question, self-reported
  probabilities and rationale lines)

## [3.3.0] - 2026-11-10

### Added

- Images in evaluations (TypeSafe Jev 1.13+ and vision chat models): `ailloy eval --attach FILE`
  (repeatable; the state gets `image` or `images`), and in the library `EvalImage`
  (`from_path`/`from_bytes`/`new` with your own reference) passed through the new `EvalOptions`
  to `Client::eval_with` (also on `blocking::Client`). TypeSafe nodes send them natively with the
  images opt-in header and check TypeSafe's limits first (PNG/JPEG, 280 to 1568 px per side,
  16 MiB, every image referenced) with actionable errors; chat nodes attach them to every
  per-question call
- Box questions (TypeSafe Jev 1.14+): `ailloy eval --attach photo.jpg --box "the mug"` (and `box:`
  in questions files) returns where something is as `top`/`bottom`/`left`/`right` fractions plus a
  confidence. Library: `Question::bounding_box`, `Answer::Box`, `BoundingBox` (with `to_pixels`).
  Chat nodes refuse box questions with a hint to use a TypeSafe node
- Long context for TypeSafe: `ailloy eval --long-context`, `EvalOptions::long_context`, or the node
  default `eval.long_context: "true"` raise the context limits to 262k tokens
- `Provider::evaluate_with` (default method; existing providers keep working unchanged)
- Jev pricing ($0.042 per 1M input tokens, output free) and a token/cost line after
  `ailloy eval` text output (hidden by `-q` and `--json`)

## [3.2.0] - 2026-11-09

### Added

- Cost estimates: every CLI call now prints an estimated USD cost next to the token count, video
  prints the cost of the generated seconds, and interactive chat shows each reply's cost, the
  running session total, a new `/cost` command and the session total on exit. Prices come from a
  built-in table of public list prices (gpt-6.1-sol/terra, gpt-6/5.6 families, gpt-image-2.5
  flare/sunburst, gpt-image-2/1, MAI-Image-2.x, text-embedding-3, sora-2), overridable per node
  with the new `chat.price_input`, `chat.price_output`, `image.price_input`, `image.price_output`,
  `embedding.price_input` and `video.price_second` defaults. Library API: `ailloy::pricing`
  (`price_for_node`, `builtin_price`, `Price::cost_of`, `CostTracker`, `format_usd`)
- `xhigh` and `max` image quality levels (gpt-image-2.5-flare and gpt-image-2.5-sunburst), accepted
  by `--quality` and the `image.quality` node default

### Fixed

- Streaming chat (`--stream`, interactive mode) now retries without `temperature` when the model
  only accepts its default, as non-streaming chat already did. Previously
  `ailloy chat --stream --temperature 0.2` failed with HTTP 400 on gpt-6.1-sol, gpt-6.1-terra and
  other reasoning models (OpenAI, Azure OpenAI, Foundry, Anthropic and Vertex)
- Streams no longer end with a second, empty `Done` event (OpenAI, Azure OpenAI, Foundry, Anthropic
  and Ollama sent one when the connection closed after the end marker), which printed an extra
  blank line after streamed replies
- Image token counts now sum every variant's usage instead of showing the first one only (MAI
  image models report usage per image)

## [3.1.0] - 2026-10-11

### Added

- `ErrorKind` and `ailloy::error_kind(&err)`: classify any error as `Auth`, `QuotaExhausted`,
  `RateLimited`, `Unavailable`, `InvalidRequest`, `Network` or `Other`, so tools can tell "out of
  credits" from "bad key" from "try again later" without parsing provider messages.
  Out-of-credit responses (OpenAI 429 `insufficient_quota`, Anthropic "credit balance is too low",
  HTTP 402) map to `QuotaExhausted`, not to a rate limit
- `ClientError::kind()` and `ProviderError` (the error behind every non-success provider
  response, carrying `status` and `kind`). Error messages are unchanged

## [3.0.1] - 2026-10-07

### Changed

- YAML library switched from the deprecated `serde_yaml` to `serde_norway`, its maintained
  drop-in fork. Same YAML format: existing config files load unchanged and saved configs are
  byte-identical, so no config migration is needed
- Docs, code comments, CLI help text and error messages no longer use em-dashes
- CI fails the build if an em-dash (U+2014) appears anywhere in the repository

## [3.0.0] - 2026-10-07

### Breaking changes

#### Library

| Change | Migration |
|---|---|
| `Capability::Eval` added | add an arm or `_ =>` to exhaustive matches |
| `ProviderKind::TypeSafe` added | same |
| `Task::Evaluation` added | same |
| `Capability`, `ProviderKind` and `Task` are now `#[non_exhaustive]` | add `_ =>`; future additions are non-breaking |
| `ProviderKind::supported_capabilities()` no longer always contains `Chat` (TypeSafe is eval-only) | check capabilities before calling `chat` |
| `ALL_CAPABILITIES`, `ALL_TASKS` and `ALL_CAPABILITY_KEYS` include `eval` | none, or filter it out |
| `Provider` gains `evaluate()` with a default (chat emulation) | override it to opt a custom provider out |
| `Calibration` and `EvalResponse` are `#[non_exhaustive]` | add `_ =>` to matches on `Calibration`; build responses with `EvalResponse::new(...)` |

#### Config files

- A config that contains a `typesafe` node, the `eval` capability or `defaults.eval` cannot be read by tools built on ailloy 2.x (they fail with "unknown variant"). Upgrade every tool that shares `~/.config/ailloy/config.yaml` to ailloy 3.0.

#### CLI

- `ailloy eval`: `-c/--criteria` and `--criteria-file` are removed; use `--yes-no "<question>"` or `--questions <file>`.
- `--threshold` now gates the yes/no probability (default 0.5) instead of the judge's self-reported score; the judge's own pass/fail verdict is gone.
- `--json` output changed: `{model, calibration, pass, answers: {<id>: {type, ..., confidence, normalized_score (score only), pass, outcome, rationale?}}, usage}`.
- New exit code 4: gates passed but an answer is below `--min-confidence`.
- Question validation errors (for example an empty question text) are detected before any client is built and exit 2.
- Client and config construction errors (unknown `--node`, nothing configured, missing API key) exit 2; duplicate or empty option keys, more than 255 options and score `--min` greater than `--max` are usage errors (exit 2).

### Added

- `eval` capability: typed `YesNo`, `Choice` and `Score` questions over a state (`Client::eval`, `Client::eval_one`, blocking mirrors), with probabilities and confidence on every answer.
- `typesafe` provider (TypeSafe Jev): calibrated probabilities, all questions in one request, `TYPESAFE_API_KEY` discovery, config dashboard support (new `Q` column in the node table).
- Chat nodes serve `eval` too (one structured-output call per question, at most 4 at once; answers marked self-reported).
- `ailloy eval --choice/--option/--expect`, `--score/--level/--min/--max`, `--questions <yaml|json>` (YAML or JSON), `--min-confidence`, `--yes-means/--no-means`.
- A question the judge did not answer is reported as `FAIL  no answer returned for question '<id>'` (JSON: `{"pass": false, "outcome": "fail", "error": "no answer returned"}`).
- `defaults.eval` routing, falling back to the default chat node.
- `examples/eval.rs`.
- `EvalResponse` and `Usage` derive `Serialize`, and `EvalResponse::new(...)` constructs a response.
- `ailloy eval --questions` output (text and JSON) follows the order of the questions file, not alphabetical order.
- Chat-emulated eval stops starting new calls after the first failing question and tolerates prose around the JSON answer; TypeSafe's own `choice` is used when present, and 429/529 errors include TypeSafe's message.

## [2.2.1] - 2026-09-28

### Fixed

- Image generation with Microsoft's MAI image models (`MAI-Image-2.6-Flash`, `MAI-Image-2.5`, ...)
  on Microsoft Foundry failed with `HTTP 404: Requested path is not found`, because Microsoft moved
  these models off the OpenAI-compatible `/openai/v1/images/*` surface
  ([#2](https://github.com/mklab-se/ailloy/issues/2)). Foundry deployments whose name contains
  `MAI-Image` are now sent to the dedicated `/mai/v1/images/generations` and
  `/mai/v1/images/edits` endpoints, with the MAI request shape:
  - `--size WxH` is sent as `width`/`height` (the MAI API silently ignores `size`), validated
    client-side: each side at least 768px, at most 2,359,296 pixels for 2.6 models and 1,048,576
    for 2.5 models.
  - `--variants N` issues N requests, since the MAI API returns one image per call and ignores
    `n`; token usage is summed across them.
  - Image edits (`--ref`) accept up to five PNG or JPEG reference images.
  - Output is always PNG. `--quality`, `--format jpeg`/`-o *.jpg`, `--compression`,
    `--background`, `--moderation`, `--fidelity` and `--mask` now fail with an actionable error
    instead of being silently ignored.

## [2.2.0] - 2026-09-22

### Changed

- `reqwest` upgraded 0.12 → 0.13: the `rustls-tls-native-roots` feature is renamed `rustls`, and
  moves to `rustls-platform-verifier` (validates against the live OS trust store instead of a
  bundled CA list) with `aws-lc-rs` as the crypto provider (was `ring`). No API or behavior change
  for ailloy's own surface; live-verified against Microsoft Foundry chat and embedding endpoints.
- Building from source on Windows now needs [NASM](https://www.nasm.us/) and
  [CMake](https://cmake.org/) on `PATH` to compile `aws-lc-rs`'s optimized assembly routines; macOS
  and Linux need nothing extra. `cargo binstall` and Homebrew are unaffected (pre-built binaries).
  The release workflow's Windows build installs NASM via `ilammy/setup-nasm@v1`.

## [2.1.3] - 2026-09-22

### Fixed

- Image generation no longer fails with `missing field input_tokens` on models that report
  usage with a different vocabulary than gpt-image. MAI-Image-2.x on Microsoft Foundry
  returns `num_input_text_tokens` / `num_input_image_tokens` / `num_output_tokens` (and no
  total); these are now mapped to prompt/completion/total tokens, and an unrecognized
  `usage` shape yields no usage instead of discarding the generated image.

### Changed

- Documented MAI-Image as a supported Microsoft Foundry image deployment alongside
  gpt-image-2 (README.md, the `ai-reference` skill doc).

## [2.1.2] - 2026-09-22

### Changed

- Dependencies refreshed to the latest compatible versions (lockfile only; no manifest
  changes). `reqwest` stays on 0.12 and `serde_yaml` on 0.9 per the template's documented pins.
- Migrated the `/release` workflow from `.claude/commands/release.md` to
  `.claude/skills/release/SKILL.md`, matching the current `rusty-tmpl` template: it now updates
  the local toolchain before releasing and watches the release workflow to completion instead of
  stopping at the tag push.

## [2.1.1] - 2026-09-16

### Changed

- Dependencies refreshed to the latest compatible versions (lockfile only; no manifest
  changes). MSRV stays 1.88, which `ratatui` 0.30 and `keyring` 4 require.
- CI and the release workflow lint all targets (`cargo clippy --all-targets`), matching the
  local gate and the template.

## [2.1.0] - 2026-09-06

### Added

- Supply-chain transparency for release builds: binaries are built with `cargo auditable`
  (dependency list embedded in the executable, readable with `cargo audit bin` or `syft`), and
  a per-target CycloneDX 1.5 SBOM (`ailloy-vX.Y.Z-<target>.cdx.json`) is attached to every
  GitHub release.

### Fixed

- Azure OpenAI / Microsoft Foundry with `azure_cli` auth: notices the Azure CLI prints to stdout
  (e.g. upgrade hints) no longer end up in the `Authorization` header, which surfaced as an
  intermittent "failed to parse header value" error.

### Changed

- Dependencies upgraded to current majors: `keyring` 3 → 4 (default feature set; the Linux
  Secret Service backend is now pure-Rust `zbus`, so no vendored libdbus), `ratatui` 0.29 → 0.30,
  `crossterm` 0.28 → 0.29, `inquire` 0.7 → 0.9, `colored` 2 → 3, `dirs` 5 → 7, `base64` 0.22 → 0.23,
  plus `cargo update` across the lockfile. `reqwest` stays on 0.12: 0.13 switches the TLS
  provider to `aws-lc-rs`, which needs cmake/NASM on Windows for `cargo install` users.
- MSRV raised from 1.86 to 1.88 (required by `keyring` 4).
- CI/release workflows moved to the Node 24 action majors (`checkout@v7`, `upload-artifact@v7`,
  `download-artifact@v8`, `action-gh-release@v3`).

## [2.0.4] - 2026-07-16

### Fixed

- Config TUI: the `[ Discover via Azure CLI ]` action in the add-node form now
  sits directly beneath the provider selector (it prefills the fields below
  it), and is worded "Azure CLI" instead of "az CLI"

## [2.0.3] - 2026-07-16

### Fixed

- `--help` polish: example blocks use comment-above style instead of inline
  trailing notes, global flags (`-v`, `-q`, `--no-color`) always render after
  command-specific flags, and flag descriptions no longer repeat the values
  clap already lists under `[possible values: ...]`

## [2.0.2] - 2026-07-16

### Added

- Dynamic shell completion: `--node` and node-id positionals
  (`ai config set-default|edit-node|delete-node|show-node|set-key`) complete
  from your configured nodes, each annotated with its provider and model;
  register with `source <(COMPLETE=zsh ailloy)` (zsh),
  `source <(COMPLETE=bash ailloy)` (bash), or `COMPLETE=fish ailloy | source`
  (fish). Enum flags (`image --quality/--style/--format/--background/`
  `--moderation/--fidelity`, `ai config set-default --task`) now complete and
  validate their values. `ailloy completion <shell>` continues to emit the
  static script. See INSTALL.md.
- `--help` now shows worked examples on the top level and on
  `chat`/`image`/`video`/`embed`/`eval`, including parameterized ones
  (portrait/high-quality images, landscape vs portrait video)
- The emitted agent skill (`ailloy ai skill --emit`) explains when an AI
  agent should (and should not) reach for ailloy, and now covers embeddings,
  `eval`, structured output (`--json`/`--schema`), `--raw`, and `-o` routing

### Fixed

- `ailloy image -o file.jpg --compression 85` works without an explicit
  `--format`: format inference from the `-o` extension and node defaults now
  resolve before option validation
- AI-agent reference: the provider matrix wrongly said Microsoft Foundry has
  no image support; documented the full per-node defaults key table and
  current `--quality` values

## [2.0.1] - 2026-07-16

### Fixed

- `ailloy ai` / `ailloy ai status` now include the Embedding row; capability
  lists are driven by a single `ALL_CAPABILITY_KEYS` constant so they cannot
  drift again
- The update banner only appears when the published version is actually
  newer (semver comparison), so a stale version cache no longer suggests a
  downgrade such as `2.0.0 -> 1.1.0`
- The default `★` marker in the config TUI's last capability column no
  longer renders clipped/smaller: the column now leaves an empty cell before
  the table border, like the other columns

## [2.0.0] - 2026-07-16

Ailloy 2.0: Foundry image generation, a full gpt-image parameter surface,
sora-2 video generation, multimodal chat attachments, per-node default
parameters, and a full-screen ratatui config dashboard. The message content
model changes shape to support attachments, which is why this is a major
version bump. See `MIGRATION.md` for the upgrade path from 1.x.

### Added

- **Image generation on Microsoft Foundry (`gpt-image-2`)**: `ProviderKind::MicrosoftFoundry`
  now supports the `image` task and `FoundryClient` implements `generate_images`,
  following the same v1-vs-dated endpoint rule as chat
- **Full gpt-image parameter surface on `ImageOptions`**: `output_format`
  (png/jpeg/webp), `compression` (0-100, jpeg/webp only), `n`/variants (1-10),
  `background` (transparent/opaque/auto), `moderation` (auto/low),
  `input_fidelity` (high/low), `reference_images` (`Vec<PathBuf>`), and `mask`;
  validated client-side with actionable errors (e.g. webp rejected on
  Azure/Foundry, DALL·E-only params rejected on gpt-image and vice versa)
- **Image edits endpoint**: supplying `reference_images` (and optionally
  `mask`) switches OpenAI/Azure/Foundry image requests to the multipart
  `images/edits` API instead of `images/generations`; shared request/response
  logic lives in the new `openai_images` module
- **Multi-image results**: `Provider::generate_images` / `Client::generate_images`
  / `Client::generate_images_with` (and `blocking` equivalents) return
  `Vec<ImageResponse>`; `ImageResponse` gained `usage: Option<Usage>`
- **`ailloy image` new flags**: `--format`, `--compression`, `--variants`,
  `--background`, `--moderation`, `--fidelity`, `--ref FILE` (repeatable,
  switches to edits), `--mask FILE`. With `--variants`, results are written as
  `name.png`, `name-2.png`, `name-3.png`, ...
- **Video generation (sora-2)**: `Capability::Video` / `Task::VideoGeneration`
  (config key `video`), implemented for Azure OpenAI and Microsoft Foundry
  nodes with a Sora deployment via the OpenAI-style **Videos API**
  (`POST/GET/DELETE {base}/openai/v1/videos[/{id}][/content]`; no
  `?api-version` on the v1 surface, appended only for dated nodes). Sizes are
  model-dependent (e.g. `720x1280`, `1280x720`); `seconds` is commonly 4, 8,
  or 12; `--variants` is implemented as N parallel video creations (the API
  has no multi-variant field), so a multi-variant `VideoJob.id` is the
  per-video ids joined with `+`. Polling uses 2s→10s backoff and a 15-minute
  overall timeout; video/content artifacts expire ~24h after completion. New
  `Provider`/`Client` methods: `generate_video`, `generate_video_with`,
  `generate_video_with_progress`, `create_video_job`, `get_video_job`,
  `download_video`, `delete_video_job`; `blocking::Client` gained the
  synchronous equivalents `generate_video`, `generate_video_with`, and the
  job pass-throughs `create_video_job`, `get_video_job`, `download_video`,
  `delete_video_job` (no progress-callback variant on the blocking client)
- **`ailloy video` command**: `ailloy video "prompt" [-o clip.mp4] [--size WxH]
  [--seconds N] [--variants N] [--node ID] [--raw]`, with a spinner and
  per-transition status line (queued → preprocessing → running/processing →
  succeeded/failed). `ailloy chat "..." -o out.mp4` also routes to video
  generation, mirroring image/SVG output routing
- **Multimodal chat messages**: `Message.content` is now `MessageContent`
  (`Text(String)` / `Parts(Vec<ContentPart>)`, `#[serde(untagged)]` so
  existing plain-string wire/storage formats are unaffected).
  `Message::user_with_attachments(text, &[PathBuf])` builds a message with
  inferred media types (images, PDF, common text formats); `.text()`,
  `.as_text()`, `.has_attachments()` helpers ease reading content. Provider
  mapping covers OpenAI/Azure/Foundry (content-part arrays), Anthropic
  (image/document blocks), Vertex (`inline_data` parts), and Ollama (`images`
  array + inlined text); local agents and Ollama-with-non-text-files return an
  actionable `Unsupported` error instead of silently dropping attachments
- **`ailloy chat --attach FILE`** (repeatable): attaches images, PDFs, or text
  files to a chat message; works in single-shot, stdin, and interactive modes
  (interactive mode attaches only to the first turn)
- **Per-node default parameters**: `AiNode.node_defaults` (`defaults:` map
  under a node in YAML) now resolves into requests: explicit call options >
  node defaults > provider defaults. New `params.rs` module is the single
  source of truth for recognized keys (`image.size`, `image.quality`,
  `image.format`, `image.compression`, `image.background`, `image.variants`,
  `video.size`, `video.seconds`, `video.variants`, `chat.temperature`,
  `chat.max_tokens`, `embedding.dimensions`, with the legacy bare `dimensions`
  key still read), their value shapes, and provider applicability, used for
  both request-time resolution and TUI editing
- **Full-screen ratatui config dashboard**: `ailloy ai config` (on a TTY) now
  opens a two-pane node table + detail view (`src/tui/`). Keys: `↑`/`↓`/`j` to
  navigate, `Tab` to switch focus, `Enter` to edit a per-node default, `a` add,
  `e` edit, `x` delete, `d` set capability default, `k` store a keychain key,
  `t` test connectivity, `q`/`Esc` quit. The detail pane's Defaults section
  lists every registry parameter valid for the node's provider/capabilities,
  with enum values via a select popup and numeric/size values via a validated
  input popup, and shows "not configurable for this provider" where relevant.
  The add/edit form is a provider selector with dynamic per-provider fields, an
  auth selector, and capability toggles; Azure OpenAI / Microsoft Foundry offer
  az-CLI discovery (subscription → resource → deployment) behind a consent
  modal. Non-TTY invocations still fall back to printing status
- **`dall-e-3` retirement entry**: Azure retired `dall-e-3` on 2026-03-04;
  `ailloy ai status` now warns and suggests `gpt-image-2`
- **`MIGRATION.md`**: full 1.x → 2.0 upgrade guide (message content enum,
  deprecated image methods, the new `video` capability, node defaults, and
  attachment support)

### Changed

- **`inquire` is now a `cli`-only dependency**: it backs `ai config set-key`'s
  key prompt only; the `config-tui` feature no longer pulls it in (dashboard
  interaction is all ratatui/crossterm)
- **Strict JSON schemas are auto-patched with `additionalProperties: false`**
  as required by OpenAI-family APIs (Azure/Foundry/OpenAI strict `json_schema`
  mode): every object node in a `--schema` document gets it inserted
  automatically, so users no longer have to hand-add it; explicit values are
  preserved

### Breaking

- **`Message.content` is `MessageContent`, not `String`**: constructors
  (`Message::user/system/assistant`) are unchanged and still accept
  `&str`/`String`, but any code that *read* `.content` as a string must switch
  to `.text()` or `.as_text()`. Serialization of plain-text messages is
  byte-identical to 1.x (`#[serde(untagged)]`), so stored histories and wire
  formats are unaffected. See `MIGRATION.md` §1
- **`config_tui::add_node_interactive` and `edit_node_interactive`** now run
  the ratatui single-form session; `edit_node_interactive` is now `async`. The
  `inquire`-based interactive prompts and the crossterm table UI have been
  removed from `config_tui`
- **`ImageResponse` gained a `pub usage: Option<Usage>` field, and
  `ImageOptions` gained 8 new pub fields** (`output_format`, `compression`,
  `n`, `background`, `moderation`, `input_fidelity`, `reference_images`,
  `mask`). Neither type is `#[non_exhaustive]`, so 1.x code that constructs
  either via a struct literal or exhaustively destructures them will fail to
  compile until updated (use `..Default::default()` / partial destructuring)

### Deprecated

- **`Client::generate_image_with` / `blocking::Client::generate_image_with`**:
  use `generate_images_with`, which returns `Vec<ImageResponse>` since some
  image models can return multiple variants; the deprecated method still
  returns just the first one
- **`ImageOptionsBuilder::style`**: DALL·E-only hint that gpt-image models
  ignore; prefer `.output_format()` / `.background()` / `.moderation()` /
  `.input_fidelity()`

### Fixed

- **`ailloy image ... -o file.png`** now honors the `-o` filename extension as
  the output format (priority: `--format` flag > `-o` extension > node
  default), so `-o frog.png` no longer saves JPEG bytes when a node defaults to
  `image.format: jpeg`
- **`ailloy ai status` (subcommand form)** now includes the `video` capability
  in its printed status, matching the bare `ailloy ai` output
- **`ailloy chat --attach ... -o file.svg`** now routes attachments through
  the SVG-via-chat generation path instead of dropping them
- **Config TUI terminal guard** now cleans up raw mode even when a later setup
  step (alternate screen, mouse capture) fails, avoiding a corrupted terminal
  on startup error

## [1.1.0] - 2026-07-07

### Added

- **Folder-local configuration, closest-wins**: the nearest `.ailloy.yaml`
  (walking up from the working directory) now fully defines the nodes and
  defaults for that folder/repository; the machine-wide config applies only
  where no local file exists. Add `extends: global` to a local file to merge
  over the global config instead (the pre-1.1 behavior). Tool consents always
  come from the global config (security decisions are never per-folder).
- `ailloy ai config init-local [--extends-global]` writes a starter
  `.ailloy.yaml`; `ailloy ai status` shows which config file is active.
- `Config::load_from_dir` / `Config::load_local_from` and the `ConfigSource`
  enum for library consumers.

## [1.0.0] - 2026-07-07

Ailloy 1.0. The library API (nodes, `Client`, capabilities, config) has been stable in practice across several dependent tools, and this release rounds out the story for shipping AI-enabled Rust tools: secure key storage, structured output, script-friendly evaluation, and a programmatic config API. From here on, breaking changes bump the major version per SemVer.

### Added

- **`ailloy eval` command**: LLM-as-judge evaluation with script-friendly exit codes, built for integration tests of non-deterministic AI output. Criteria via `--criteria/-c` or `--criteria-file`; input via argument, `--file`, or stdin; `--context` for judge background; `--node` to pick the judge; `--threshold` to gate on a 0.0–1.0 score instead of the judge's verdict; `--json` for a machine-readable verdict. Exit codes: 0 pass, 1 fail, 2 usage error, 3 provider error
- **Structured JSON output**: `ChatOptions.response_format` with `ResponseFormat::JsonObject` and `ResponseFormat::JsonSchema`, plus builder methods `.json()` and `.json_schema(name, schema)`. Native `response_format`/`response_schema` on OpenAI, Azure OpenAI, Microsoft Foundry, Ollama, and Vertex AI; prompted JSON on Anthropic
- **`ailloy chat --json` and `--schema FILE`**: force the CLI response to be a single JSON object, or to strictly match a JSON Schema file
- **`Auth::Keychain`: API keys in the OS keychain**: macOS Keychain, Windows Credential Manager, and Linux Secret Service via the `keyring` crate (service `ailloy`, account = node ID). New `keychain` default feature. `ailloy ai config set-key <node>` stores a key and switches the node's auth to `keychain: true`
- **Programmatic config API** for dependent tools: `AiNode::new(provider)`, `Config::ensure_node` (insert without overwriting user config), `Config::upsert_node`, `Config::set_default_for`, and `ailloy::config::{keychain_secret, set_keychain_secret, delete_keychain_secret}`
- **`ailloy ai test --all`**: pings every configured node (chat and embedding) with latency reporting; exits 1 if any node fails
- **Model retirement warnings**: `ailloy ai status` warns when a configured model has a scheduled (or past) retirement date and suggests a replacement (`src/retirement.rs`)
- **Streaming token usage**: streaming responses now report token usage in the final chunk
- **`examples/` directory**: `chat.rs` (library quickstart with structured output), `configure.rs` (programmatic config for dependent tools), `eval.sh` (LLM-as-judge integration-test pattern)

### Changed

- **Breaking: Azure OpenAI and Microsoft Foundry default to the unified `/openai/v1/` surface**: no dated `api-version` query parameter, and the `model` request field carries the deployment name. Nodes with an explicit `api_version` in config keep the legacy dated endpoints (`/openai/deployments/...` and `/models/...` respectively)
- **Breaking: `Client::azure` and `Client::foundry` now take `Option<String>` for `api_version`**: pass `None` for the unified v1 surface, `Some(version)` to pin the legacy dated endpoints
- **Breaking: `AzureOpenAiClient::new` and `FoundryClient::new` dropped the `api_version` parameter**: they now target the v1 surface; use `AzureOpenAiClient::with_api_version` / `FoundryClient::with_api_version` for legacy dated endpoints
- **Sampling guard**: all HTTP providers retry once without `temperature` when a model rejects sampling parameters (gpt-5.x/o-series, newest Claude, Gemini 3), instead of surfacing a provider error
- **Default models refreshed**: suggested OpenAI model `gpt-4o` → `gpt-5.4-mini`, Anthropic `claude-sonnet-4-6` → `claude-sonnet-5`
- **Anthropic default `max_tokens` raised from 4096 to 8192**: avoids silently truncating long answers

### Not included

- **Tool calling**: deliberately left out of 1.0; the design proposal lives at `docs/proposals/tool-calling.md` and is tracked in [#1](https://github.com/mklab-se/ailloy/issues/1)

## [0.8.0] - 2026-04-14

### Changed

- Bump MSRV from 1.85 to 1.86
- Update all dependencies to latest compatible versions
- Bump `actions/upload-artifact` from v4 to v5 in release workflow

## [0.7.3] - 2026-04-13

### Added

- Auto-detect dimensions for well-known embedding models: `EmbeddingMetadata.dimensions` is now populated automatically for models like `text-embedding-3-large` (3072), `text-embedding-3-small` (1536), `nomic-embed-text` (768), and others without needing explicit `defaults.dimensions` in the node config

## [0.7.2] - 2026-04-13

### Changed

- Bump `actions/checkout` from v4 to v5 in CI and release workflows for Node.js 24 support

## [0.7.1] - 2026-04-13

### Fixed

- Azure Search vectorizer export now supports Microsoft Foundry nodes; it converts `.services.ai.azure.com` endpoints to the `.openai.azure.com` variant that Azure AI Search expects
- Config TUI now shows an "Embedding" capability column with default indicators
- Config TUI right margin fix: capability column labels are no longer clipped at the terminal edge

## [0.7.0] - 2026-04-13

### Added

- **Embedding support**: first-class embedding capability across OpenAI, Azure OpenAI, Ollama, Vertex AI, and Microsoft Foundry
- **`Client::embed()`, `Client::embed_with()`, `Client::embed_one()`**: async and blocking convenience methods for generating embeddings (`Vec<f32>`)
- **`EmbeddingMetadata`**: queryable struct for embedding node configuration (provider, model, endpoint, deployment, dimensions, auth)
- **`EmbeddingMetadata::to_azure_search_vectorizer()`**: generates ready-to-use Azure AI Search vectorizer JSON, including API key when configured
- **`Capability::Embedding`** and **`Task::Embedding`**: config routing for embedding nodes with `defaults.embedding` config key
- **`ailloy embed` CLI command**: `ailloy embed "text"` generates embeddings; `--full` prints full JSON vector; `--info` shows node metadata; `--azure-vectorizer NAME` outputs Azure AI Search vectorizer config

## [0.6.0] - 2026-03-20

### Added

- **`ailloy ai skill` command**: helps set up Claude Code skills for ailloy. `--emit` outputs a ready-to-save skill markdown file, `--reference` outputs full up-to-date CLI reference documentation for agent consumption
- **`ailloy ai status` command**: show AI configuration status (same as running `ailloy ai` without a subcommand)
- **Embedded AI reference documentation**: `src/doc/ai-reference.md` bundled into the binary via `include_str!` for runtime access

## [0.5.2] - 2026-03-18

_Patch release, no functional changes._

## [0.5.1] - 2026-03-18

### Added

- **`ailloy image` command**: dedicated image generation command. `ailloy image "prompt"` generates an image directly, with auto-generated filenames, `--size`, `--quality`, and `--style` options
- **`ailloy image -i`**: interactive mode where Ailloy interviews you about the image you want to create, then generates it with your approval before proceeding
- **Interactive greetings**: `ailloy chat -i` and `ailloy image -i` now show a model-generated greeting when starting, with a spinner while waiting for the response. The assistant identifies itself as Ailloy

### Changed

- **Shared CLI utilities**: extracted `Spinner`, `ThinkFilter`, `strip_think_blocks`, and `file_hyperlink` into `commands/util.rs` for reuse across chat and image commands

## [0.5.0] - 2026-03-18

### Added

- **Interactive table-based config TUI**: `ailloy ai config` now shows a keyboard-navigable table of all AI nodes with capability columns. Arrow keys to navigate, `a` to add, `Enter` to edit, `d` to delete, `q` to quit
- **Form-based node editor**: pressing Enter on a node opens an inline form with text fields, capability checkboxes, and default toggles. No more dropping out of the TUI into a different prompt style
- **`config-tui` feature flag**: new feature that gates interactive config wizards, status display, enable/disable, and test functions behind `inquire` + `colored` + `crossterm` deps. The `cli` feature implies `config-tui`. Library consumers can opt into `config-tui` without pulling in clap: `ailloy = { version = "0.5", default-features = false, features = ["config-tui"] }`
- **`ailloy::config_tui` module**: shared interactive configuration TUI for consumer projects (hoist, cosq, mdeck). Provides `print_ai_status()`, `print_nodes_list()`, `run_interactive_config()`, `add_node_interactive()`, `edit_node_interactive()`, `run_test_chat()`, `enable_ai()`, `disable_ai()`, `is_ai_active()`, `reset_config()`, and consent helpers
- **`ailloy::azure_discover` module**: Azure CLI wrappers moved from CLI-only to library level, accessible to consumer projects with `config-tui` feature
- **`ailloy ai` command**: new unified AI management command with subcommands: `config`, `test`, `enable`, `disable`
- **`ailloy ai config` subcommands**: `add-node`, `edit-node`, `delete-node`, `set-default`, `list-nodes`, `show-node`, `show`, `set`, `get`, `unset`, `reset`

### Changed

- **CLI command restructure**: `ailloy config`, `ailloy nodes`, and `ailloy discover` are now under `ailloy ai config`. Old commands still work with deprecation notices
- **Positioning and docs messaging**: clarified Ailloy as library-first for Rust tool builders who need vendor-flexible AI integration for end users; reframed CLI as optional/secondary across README, install docs, crate metadata, and CLI-facing text

### Removed

- **Embedding support**: `Capability::Embedding`, `EmbeddingResponse`, `Task::Embedding`, and all provider `embed()` implementations removed. Ailloy now supports Chat and Image Generation only
- **`Client::embed()` and `blocking::Client::embed()`**: embedding API methods removed from both async and sync clients

### Deprecated

- **`ailloy config`**: use `ailloy ai config` instead
- **`ailloy nodes`**: use `ailloy ai config` subcommands instead
- **`ailloy discover`**: discovery is now integrated into `ailloy ai config` wizard

## [0.4.2] - 2026-03-04

### Fixed

- **Capability matrix**: removed Ollama and Microsoft Foundry from image generation support (neither implements `generate_image`)
- **README**: added LM Studio to providers table, added image generation examples (CLI and library), added `--raw` flag to options, fixed `--stream` description, added LM Studio config example

## [0.4.1] - 2026-03-04

### Fixed

- **Local agent CLI invocation**: each local agent binary now uses its correct non-interactive invocation: `codex exec`, `copilot --prompt`, `claude --print`. Previously all agents were invoked with `--print`, which only works for Claude.

## [0.4.0] - 2026-03-04

### Added

- **AI Nodes config model**: configuration now uses atomic "AI Nodes" (`AiNode`) instead of named providers. Each node represents a specific model from a specific provider with connection details, auth, and capability tags. Node IDs follow `{provider}/{model}` pattern (e.g., `openai/gpt-4o`, `ollama/llama3.2`).
- **`ailloy nodes` command**: new top-level command for node management: `list`, `add`, `edit`, `remove`, `default`, `show`
- **`ailloy discover` command**: auto-detect available AI providers and models from environment variables, running Ollama instances, and local CLI agents (claude, codex, copilot)
- **Discovery library API**: `discover_env_keys()`, `discover_local()`, `discover_ollama()` functions return data-only `DiscoveredNode` structs for programmatic use
- **Node aliases**: optional `alias` field on nodes for shorthand references (e.g., `alias: gpt` to reference `openai/gpt-4o` as just `gpt`)
- **Structured auth**: `Auth` enum supports `env` (environment variable), `api_key` (inline), `azure_cli`, `gcloud_cli` with explicit YAML map serialization
- **Capability enum**: explicit `Capability` enum (`Chat`, `Image`, `Embedding`) replaces string-based task routing
- **`--node` flag**: `ailloy chat --node ollama/llama3.2` to use a specific node (replaces `--provider`)
- **`Client::with_node()`**: load config and create a client for a specific node by ID or alias
- **`Client::for_capability()`**: create a client for the default node of a given capability
- **`Client::from_node()`**: create a client directly from an `AiNode` struct (no config file needed)
- **`NodeNotFound` error variant**: specific error type for missing node references
- **LM Studio provider**: added as a provider option during node setup, using the OpenAI-compatible API with `http://localhost:1234` default endpoint
- **Model listing from provider APIs**: when adding a node, ailloy fetches available models from OpenAI, Anthropic, Ollama, and LM Studio APIs and presents them in a Select prompt (with 5-second timeout and manual entry fallback)
- **Connection config reuse**: when adding a new node for a provider that already has configured nodes, offers to reuse existing connection settings (auth + endpoint)
- **Per-model capability selection**: when adding a node, users select which capabilities the model supports via multi-select prompt (auto-assigned when provider supports only one capability)
- **Think block filtering**: `<think>...</think>` reasoning blocks from models like Qwen and DeepSeek are stripped from displayed output in both streaming and non-streaming modes (full response preserved in conversation history)
- **Image generation spinner**: animated spinner shown during image generation to indicate progress
- **Smart update checker**: update notifications are suppressed when running from source (`cargo run`), and the upgrade hint adapts to install method (`brew upgrade` vs `cargo install`)

### Changed

- **Config format**: `nodes` map replaces `providers` map; `ProviderConfig` replaced by `AiNode`; this is a clean break (no migration from old format)
- **Config UI**: `ailloy config` replaced crossterm-based TUI with sequential `inquire` prompts (Select/Confirm/Text)
- **Interactive mode always streams**: `ailloy chat -i` now streams responses by default for real-time token display
- **`create_provider_from_node()`** replaces `create_provider_from_config()` in client.rs
- **`ailloy providers`** command replaced by **`ailloy nodes`**
- **OpenAI provider auth is optional**: nodes with `ProviderKind::OpenAi` and no auth configured (e.g., LM Studio) no longer fail; an empty API key is used instead

### Removed

- **`provider.rs`**: legacy `AiProvider` enum removed
- **`providers.rs`**: `ailloy providers list/detect` command replaced by `ailloy nodes list` and `ailloy discover`
- **`tui.rs`**: custom crossterm-based TUI replaced by `inquire` prompts
- **Old config format support**: configs without `nodes` key are treated as empty (clean break)

## [0.3.1] - 2026-03-04

_Patch release, no functional changes._

## [0.3.0] - 2026-03-04

### Added

- **Custom crossterm-based config TUI**: `ailloy config` now uses a custom terminal UI built with crossterm: providers grouped by capability (Chat, Image Generation, Embeddings) with `★` prefix for defaults, `>` cursor indicator, non-selectable section headers, `<add new>` per section, and keyboard shortcuts (Space=toggle default, Enter=edit, Delete/Backspace=delete, A=add, Q/ESC=quit)
- **Capability-aware provider setup**: adding a provider from a task section filters to only providers that support that task; defaults are auto-assigned and filtered by capability
- **Provider placement algorithm**: each provider appears exactly once in the TUI, placed under the task it's default for (or the first supported task if not a default)
- **Deterministic config serialization**: config fields now use `BTreeMap` instead of `HashMap`, ensuring consistent key ordering in `config.yaml` across saves
- **`ProviderKind::supports_task()`**: public method encoding the provider capability matrix (which providers support chat, image, embedding)
- **Non-interactive config commands**: `ailloy config set`, `get`, and `unset` for scripting and CI/CD (e.g., `ailloy config set providers.openai.model gpt-4o`, `ailloy config get defaults.chat`, `ailloy config unset providers.openai`)
- **Microsoft Foundry provider**: new provider supporting the Model Inference API (`*.services.ai.azure.com`) for models from multiple vendors (GPT, Llama, Mistral, etc.) via `kind: microsoft-foundry`
- **Microsoft Foundry auto-discovery**: `ailloy config` discovers AIServices resources and deployments via `az` CLI, alongside existing Azure OpenAI discovery
- **CLI tool consent system**: ailloy now asks for explicit permission before running external CLI tools (`az`, `gcloud`), with "remember my choice" option persisted in config
- **Azure OpenAI auto-discovery**: when consented, `ailloy config` uses `az` CLI to automatically discover subscriptions, Azure OpenAI resources, and deployed models
- **Consent display**: `ailloy config show` now displays tool consent status
- **Provider detection consent gating**: `ailloy providers detect` respects consent decisions for `az` and `gcloud` checks
- **Terminal hyperlinks**: saved file paths are now clickable (Cmd+click) in supported terminals (Ghostty, iTerm2, WezTerm, VS Code) via OSC 8 escape sequences
- **Accurate image dimensions**: image width/height are now read from the actual PNG/JPEG/WebP data instead of trusting API defaults
- **`--raw` flag**: `ailloy chat --raw` outputs only the raw model response (no trailing newline, no metadata, no color), ideal for piping and scripting

### Changed

- **Config UI redesign**: `ailloy config` (no subcommand) is now the primary entry point with a task-centric home screen, auto-save on every mutation. The old `ailloy config init` still works but is hidden.
- **Microsoft Foundry rebranding**: "Azure AI Foundry" renamed to "Microsoft Foundry" throughout: config kind `azure-ai-foundry` → `microsoft-foundry`, struct `AzureFoundryClient` → `FoundryClient`, all display strings and error messages updated
- **Azure OpenAI default API version**: updated from `2025-01-01` (GA) to `2025-04-01-preview` to support newer models like GPT-5.2
- **Microsoft Foundry default API version**: updated to `2024-05-01-preview` (Model Inference API)
- **`max_tokens` → `max_completion_tokens`**: OpenAI, Azure OpenAI, and Microsoft Foundry providers now use `max_completion_tokens` in API requests (required by newer models)
- **XDG config/cache paths**: config now lives at `~/.config/ailloy/` and cache at `~/.cache/ailloy/` on all platforms (respects `XDG_CONFIG_HOME`/`XDG_CACHE_HOME`), instead of macOS-native `~/Library/Application Support/`
- **Image format display**: format now shows as `PNG`/`JPEG`/`WebP` instead of `Png`/`Jpeg`/`Webp`

### Fixed

- **Microsoft Foundry 404 bug**: auto-discovered endpoints from `az cognitiveservices account list` used `*.cognitiveservices.azure.com` which doesn't serve the `/models/` path; now auto-converts to `*.services.ai.azure.com` both at discovery time and request time
- **"Try it" hint**: changed from `ailloy chat "Hello!"` to `ailloy 'Hello'` (avoids zsh `!` history expansion, uses default command)
- **Azure error messages**: API errors now include the affected resource, endpoint, and actionable next steps instead of raw error text
- **Azure OpenAI 404 with newer models**: GA API version `2025-01-01` returned "Resource not found" for models like `gpt-5.2-chat`; fixed by defaulting to preview API version
- **OpenAI image generation with gpt-image models**: `gpt-image-1` and `gpt-image-1.5` models rejected `response_format` and `style` parameters; request body is now built conditionally based on model family (gpt-image uses `output_format`, DALL-E uses `response_format`/`style`)
- **OpenAI image generation with chat models**: chat models like `gpt-5` and `gpt-4o` can now generate images via the Responses API (`/v1/responses`) with the `image_generation` tool; dedicated image models (`dall-e-*`, `gpt-image-*`) continue to use the Images API (`/v1/images/generations`)

## [0.2.0] - 2026-03-03

### Added

- **New providers:** Anthropic (Claude), Azure OpenAI, Google Vertex AI (Gemini, Imagen)
- **Unified `Provider` trait** with `Client` abstraction: `Client::from_config()`, `Client::builder()`, programmatic constructors (`Client::openai()`, `Client::anthropic()`, etc.)
- **Streaming support** for all providers via `chat_stream()` (SSE for OpenAI/Anthropic/Azure/Vertex, NDJSON for Ollama, line-buffered for local agents)
- **Image generation** via `generate_image()`: OpenAI DALL-E, Azure DALL-E, Vertex AI Imagen
- **Embeddings** via `embed()`: OpenAI, Ollama, Azure, Vertex AI
- **Conversation management**: `Conversation` struct with pluggable `ChatHistory` trait and `InMemoryHistory`
- **Blocking (sync) client**: `blocking::Client` with internal tokio runtime for non-async applications
- **Interactive mode**: `ailloy chat -i` for REPL conversations with `/quit`, `/clear`, `/help` commands
- **Streaming CLI**: `ailloy chat --stream` for real-time token output
- **Output routing**: `ailloy chat -o image.png` triggers image generation, `-o file.svg` generates SVG via chat
- **Stdin support**: pipe input via `echo "prompt" | ailloy chat`
- **Default command**: `ailloy "message"` works as shorthand for `ailloy chat "message"`
- **Chat options**: `--max-tokens`, `--temperature` flags
- **Provider auto-detection**: `ailloy providers detect` scans for available providers (env vars, running services, CLI tools)
- **Task-based defaults**: config `defaults` map routes tasks (chat, image, embedding) to different providers
- **Local project config**: `.ailloy.yaml` in current/parent directory merges with global config
- **Config wizard**: updated `ailloy config init` with all 6 provider types including auth method selection

### Changed

- Config format updated: `default_provider` replaced by `defaults` map (auto-migrated on load)
- `ProviderConfig` gains `task`, `auth`, `project`, `location`, `provider_defaults` fields
- Library users now use `Client` and `Provider` trait instead of `create_provider()` directly

## [0.1.0] - 2026-03-03

### Added

- Initial release
- Multi-provider AI support: OpenAI, Ollama, local CLI agents (Claude, Codex, Copilot)
- CLI commands: `chat`, `config init`, `config show`, `providers list`, `completion`, `version`
- Library API for Rust integration (`ailloy = { version = "0.1", default-features = false }`)
- Feature-flagged design: `cli` feature for CLI dependencies, lean library without it
- YAML-based configuration at `~/.config/ailloy/config.yaml`
- Interactive setup wizard via `ailloy config init`
- Shell completion support (Bash, Zsh, Fish, PowerShell)
- Background update checker
- CI/CD pipeline with multi-platform builds, Homebrew tap, and crates.io publishing
