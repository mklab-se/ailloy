# Migrating from ailloy 4.x to 5.0

5.0 adds managed identity auth for Azure nodes and replaces the full-screen configuration dashboard
with plain commands and questions. Most tools only need a version bump.

## 1. `match` on `Auth`

`Auth` and `AzureAuth` gained a variant and are now `#[non_exhaustive]`, so a `match` on either
outside ailloy needs a wildcard arm (`Some(_) => ...`).

## 2. Configuration looks different, the API does not

`config_tui::run_interactive_config`, `add_node_interactive` and `edit_node_interactive` keep their
signatures. Your users now see a numbered menu and line-by-line questions under `<tool> ai config`,
which work in every shell, PowerShell included. The `config-tui` feature keeps its name but pulls
in only `colored` and `rpassword`.

To offer one-command configuration in your own tool, fill in the options from your flags:

```rust
use ailloy::config::{Config, ProviderKind};
use ailloy::config_tui::{AddNodeOptions, add_node};

let mut opts = AddNodeOptions::default();
opts.provider = Some(ProviderKind::Anthropic);
opts.model = Some("claude-sonnet-5-5".into());
opts.command_prefix = Some("my-tool ai config".into()); // used in hints
add_node(&mut Config::load_global()?, opts).await?;
```

`edit_node`, `remove_node`, `set_default_node` and `discover` work the same way (`remove_node` and
`set_default_node` take the command name as their last argument). Hints in their messages name the
flags of ailloy's own CLI (`--endpoint`, `--key-stdin`, `--yes`), so use those names.

---

# Migrating from ailloy 3.x to 4.0

4.0 removes the chat emulation of `eval` and adds failover. Only decision models answer eval
now: TypeSafe Jev (`typesafe` nodes) and Microsoft-Decision on Microsoft
Foundry (`microsoft-foundry` nodes whose `model` is a Microsoft-Decision
deployment). Tools that never use eval only need a version bump.

## 1. Bump the requirement

```toml
ailloy = { version = "4.0", default-features = false, features = ["config-tui"] }
```

4.0 needs Rust 1.89 or newer (3.x needed 1.88).

## 2. Chat nodes no longer answer eval

In 3.x any chat node (OpenAI, Anthropic, Azure OpenAI, Foundry chat, Vertex,
Ollama) could answer eval with one structured-output chat call per question.
In 4.0 that path is gone, and an eval request to such a node fails with
`ClientError::Unsupported` ("eval needs a decision model").
`ProviderKind::supports_task("eval")` is true only for `TypeSafe` and
`MicrosoftFoundry`.

To migrate, deploy a decision model and point eval at it:

```yaml
nodes:
  typesafe/jev-latest:
    provider: typesafe
    model: jev-latest
    auth: { env: TYPESAFE_API_KEY }
    capabilities: [eval]
  # or Microsoft-Decision on Microsoft Foundry:
  microsoft-foundry/Decision-1.1:
    provider: microsoft-foundry
    model: Decision-1.1
    endpoint: https://<resource>.services.ai.azure.com
    auth: { azure_cli: true }
    capabilities: [eval]
defaults:
  eval: typesafe/jev-latest
```

Microsoft-Decision supports the same question types except box questions, and
has no long-context switch; both are rejected before anything is sent.

## 3. `defaults.eval` is required

`Config::default_eval_node()` (and so `Client::for_capability("eval")` and
`ailloy eval` without `--node`) no longer falls back to the default chat node.
With `defaults.eval` unset it returns an error that says to add a TypeSafe or
Microsoft-Decision node with `ailloy ai config`. `--node` still overrides.
Scripts that relied on the fallback now exit 2; set `defaults.eval` or pass
`--node`.

## 4. `Config` has a `fallbacks` field

Failover lives in a new `fallbacks:` map in the config (see the README's
Failover section). Code that builds `Config` with a struct literal adds
`fallbacks: BTreeMap::new()`, or starts from `Config::default()`.

## 5. Decision-model errors are `ProviderError`s

TypeSafe and Microsoft-Decision HTTP errors used to be `ClientError::Api`; they
are now `ProviderError`s classified from the response body. Match on
`ailloy::error_kind(&err)` instead of downcasting. Questions Microsoft-Decision
can't answer (box, long context) fail with `ClientError::Unsupported`.

## 4. Custom providers

`Provider::evaluate()` and `Provider::evaluate_with()` now default to
`ClientError::Unsupported` instead of chat emulation. A custom provider that
relied on the old default compiles unchanged but no longer answers eval:
override `evaluate_with` (and `evaluate`) if it should.

## 5. Self-reported answers

`Calibration::SelfReported` and `EvalResponse::rationale` are still in the
public API, so code that matches on them compiles, but no built-in backend
produces them any more: every answer is `Calibration::Measured` and
`rationale` is empty, so `ailloy eval` output no longer shows rationale lines
or `(model, self-reported)`.

---

# Migrating from ailloy 2.x to 3.0

This section is for maintainers of Rust tools that depend on `ailloy`. 3.0 adds
the `eval` capability and the `typesafe` provider; the breaks are all in enums
and structs that gained variants or fields. Most dependents only need a
version bump plus a few `_ =>` arms.

## 1. Bump the requirement

```toml
ailloy = { version = "3.0", default-features = false, features = ["config-tui"] }
```

**Upgrade every tool that shares `~/.config/ailloy/config.yaml` together.** A
config that contains a `typesafe` node, the `eval` capability or a
`defaults.eval` entry cannot be read by tools built on ailloy 2.x (they fail
with "unknown variant").

## 2. Exhaustive matches on `Capability`, `ProviderKind` and `Task`

New variants: `Capability::Eval`, `ProviderKind::TypeSafe` and
`Task::Evaluation`. All three enums are now `#[non_exhaustive]`, so a `match`
outside the crate needs a wildcard arm, and future variants will no longer be
breaking:

```rust
// Before (2.x)
match cap {
    Capability::Chat => ..,
    Capability::Image => ..,
    Capability::Video => ..,
    Capability::Embedding => ..,
}

// After (3.0)
match cap {
    Capability::Chat => ..,
    Capability::Image => ..,
    Capability::Video => ..,
    Capability::Embedding => ..,
    _ => .., // Eval, and anything added later
}
```

## 3. Not every provider can chat any more

`ProviderKind::supported_capabilities()` no longer always contains `Chat`:
TypeSafe is eval-only. Code that assumes "any configured node can chat"
(for example, picking the first node in the config) should check
`supported_capabilities()` or route through `Client::for_capability("chat")`.

## 4. Capability lists include `eval`

`ALL_CAPABILITIES`, `ALL_TASKS` and `ALL_CAPABILITY_KEYS` now contain `eval`.
If you iterate them to build UI (pickers, status tables, help text), either
show `eval` or filter it out.

## 5. Eval types and custom providers

- `Calibration` and `EvalResponse` are `#[non_exhaustive]`: add `_ =>` to
  matches on `Calibration`, and build responses with `EvalResponse::new(...)`
  instead of a struct literal.
- The `Provider` trait gains `evaluate()`, with a default implementation that
  emulates eval over chat. Custom providers compile unchanged; override it only
  to opt out or to supply native eval.

## 6. `ailloy eval` CLI (scripts and tests)

If a tool's tests or scripts shell out to `ailloy eval`:

- `-c/--criteria` and `--criteria-file` are gone: use `--yes-no "<question>"`
  or `--questions <file>`.
- `--threshold` gates the yes/no probability (default 0.5), not a
  self-reported score.
- `--json` output has a new shape (`answers: {<id>: {...}}`); see
  `ailloy eval --help`.
- New exit code 4: gates passed but an answer is below `--min-confidence`.
  Usage and configuration errors exit 2.

---

# Migrating from ailloy 1.x to 2.0

This guide is for maintainers of Rust tools that depend on `ailloy`. It covers
every breaking or newly-visible change in 2.0 and what to do about it.

## 1. Message content is now an enum

`Message.content` used to be a plain `String`. It is now `MessageContent`, an
enum with two variants:

```rust
pub enum MessageContent {
    Text(String),
    Parts(Vec<ContentPart>), // text interleaved with image/file attachments
}
```

**Constructors are unchanged**: `Message::user("hi")`, `Message::system(..)`,
`Message::assistant(..)` still take anything `Into<MessageContent>`, and a
`&str`/`String` argument still produces plain-text content. No call site that
only *constructs* messages needs to change.

**Reading `.content` as a `String` no longer compiles.** Update call sites
that read message content:

```rust
// Before (1.x)
let text: &str = &msg.content;
println!("{}", msg.content);

// After (2.0)
let text: String = msg.content.text();       // joins text parts, ignores attachments
let text: Option<&str> = msg.content.as_text(); // Some(..) only for plain-text content
println!("{}", msg.content);                  // Display still works (prints .text())
```

If you need to branch on whether a message carries attachments:

```rust
match &msg.content {
    MessageContent::Text(s) => { /* plain text, s: &String */ }
    MessageContent::Parts(parts) => {
        for part in parts {
            match part {
                ContentPart::Text { text } => { /* .. */ }
                ContentPart::Image { data, media_type } => { /* .. */ }
                ContentPart::File { data, media_type, filename } => { /* .. */ }
            }
        }
    }
}
```

Or use the convenience helpers: `msg.content.text()`, `.as_text()`,
`.has_attachments()`.

**Serialization and stored histories are unaffected.** `MessageContent` is
`#[serde(untagged)]`: a text-only message still serializes to (and
deserializes from) a bare JSON/YAML string, as in
`{"role":"user","content":"hello"}`: byte-for-byte identical to 1.x. Existing
on-disk conversation histories, JSON logs, or database rows load without any
migration step. Only messages that actually carry attachments serialize to
the new tagged-array shape (`[{"type":"text",...},{"type":"image",...}]`).

## 2. Deprecated APIs

All of the following still compile and work in 2.0. They are marked
`#[deprecated]` (removal not scheduled before 3.0) so `cargo build` prints a
warning but nothing breaks.

| Deprecated | Replacement | Notes |
|---|---|---|
| `Client::generate_image_with(prompt, &opts)` | `Client::generate_images_with(prompt, &opts)` | Returns `Vec<ImageResponse>` instead of a single `ImageResponse`, since some image models (gpt-image with `n > 1`) return multiple variants. The deprecated method still returns just the first one. |
| `blocking::Client::generate_image_with(prompt, &opts)` | `blocking::Client::generate_images_with(prompt, &opts)` | Same change, sync wrapper. |
| `ImageOptionsBuilder::style(..)` | `ImageOptionsBuilder::output_format` / `.background` / `.moderation` / `.input_fidelity` | `style` (`"natural"`/`"vivid"`) is a DALL·E-only hint; gpt-image models ignore it. Prefer the other builder methods, which map to gpt-image's actual parameter surface. |

```rust
// Before (1.x)
let image = client.generate_image_with(prompt, &options).await?;

// After (2.0)
let images = client.generate_images_with(prompt, &options).await?;
let image = images.into_iter().next().context("no image returned")?;
```

## 3. New capability: `video`

`Capability::Video` and the `Task::VideoGeneration` task join `Chat` /
`Image` / `Embedding`. This means:

- `defaults.video` is a valid key in `Config` (routes to a node with video
  support, same shape as `defaults.chat` / `defaults.image`).
- `Client::for_capability("video")` / `Client::for_task(Task::VideoGeneration)`
  work like they do for the other capabilities.
- `AiNode.capabilities` can include `Capability::Video`.
- New `Client::generate_video` / `generate_video_with` /
  `generate_video_with_progress`, and the `ailloy video` CLI command (see
  `ailloy video --help`).

Currently only Azure OpenAI and Microsoft Foundry nodes with a Sora
deployment support video generation; other providers return
`ClientError::Unsupported`. Under the hood this uses the OpenAI-style Videos
API (`POST/GET/DELETE {base}/openai/v1/videos`), following the same
v1-vs-dated endpoint rule as chat/images (no `?api-version` on the v1 surface,
appended only for dated nodes). Sizes are model-dependent (e.g. `720x1280`,
`1280x720`) and clip duration is commonly 4, 8, or 12 seconds. The Videos API
has no multi-variant field, so `--variants` is implemented as N parallel video
creations and a multi-variant `VideoJob.id` is the per-video ids joined with
`+`. Video/content artifacts expire ~24h after completion.

## 4. Node-level default parameters

Each `AiNode` gained an optional `defaults` map (`node_defaults` in Rust,
serialized as `defaults:` under the node in YAML) for per-node parameter
defaults, distinct from the capability-routing `defaults:` map at the top of
`Config`:

```yaml
nodes:
  openai/gpt-image-2:
    provider: openai
    model: gpt-image-2
    capabilities: [image]
    defaults:
      image.quality: high
      image.format: png
      image.variants: "2"
```

Recognized keys in this release: `image.size`, `image.quality`,
`image.format`, `image.compression`, `image.background`, `image.variants`,
`video.size`, `video.seconds`, `video.variants`, `chat.temperature`,
`chat.max_tokens`, `embedding.dimensions` (also accepts the legacy bare
`dimensions` key). The full registry (including value shapes and which
providers accept each key) lives in `src/params.rs`.

Resolution is wired into request construction along the `Client`
(`from_config`/`with_node`/`for_capability`) path, so library consumers get it
without extra work: **explicit call options always win**, then node defaults,
then provider defaults. Passing an explicit `ImageOptions`/`VideoOptions`/
`ChatOptions`/`EmbedOptions` field is never overridden by a node default;
only unset fields get filled in.

Node defaults are also editable interactively: the `ailloy ai config`
dashboard's detail pane lists every registry parameter valid for the selected
node's provider and capabilities (enum values via a select popup, numeric/size
values via a validated input popup) and shows "not configurable for this
provider" for parameters the node's provider doesn't support.

## 5. Attachment support

New: `Message::user_with_attachments(text, &[PathBuf]) -> Result<Message>`
builds a user message with a text part plus one attachment part per file. The
media type is inferred from the file extension:

- Images → `ContentPart::Image`: `png`, `jpg`/`jpeg`, `gif`, `webp`
- `pdf` → `ContentPart::File` (`application/pdf`)
- Text documents → `ContentPart::File`: `txt`, `md`, `csv`, `json`, `yaml`/`yml`, `xml`, `html`

An unsupported extension or an unreadable file returns an actionable
`anyhow::Error` (extension allow-list / path in the message) rather than a
raw I/O error.

```rust
use ailloy::types::Message;

let msg = Message::user_with_attachments(
    "What's in this image?",
    &[std::path::PathBuf::from("screenshot.png")],
)?;
let response = client.chat(&[msg]).await?;
```

**CLI:** `ailloy chat` gained `--attach FILE` (repeatable). In
`-i`/`--interactive` mode, `--attach` files are attached to the first user
message only (subsequent turns in the session are plain text).

```bash
ailloy chat "What's in this image?" --attach screenshot.png
ailloy chat "Summarize these" --attach report.pdf --attach notes.txt
```

**Provider support:**

| Provider | Images | PDF | Text files |
|---|---|---|---|
| OpenAI | yes | yes | yes |
| Azure OpenAI | yes | yes | yes |
| Microsoft Foundry | yes | yes | yes |
| Anthropic | yes | yes | yes |
| Vertex AI (Gemini) | yes | yes (inline data) | yes |
| Ollama | yes | no (errors) | inlined as text into the prompt |
| Local agents (claude/codex/copilot CLI) | no (errors) | no (errors) | no (errors) |

Local agents and Ollama-with-non-text-files return
`ClientError::Unsupported`/an actionable error rather than silently dropping
the attachment. Check `msg.content.has_attachments()` before routing to
those providers if you build tools that might send attachments to any
configured node.
