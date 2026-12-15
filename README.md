<p align="center">
  <img src="https://raw.githubusercontent.com/mklab-se/ailloy/main/media/ailloy-horizontal.png" alt="ailloy" width="600">
</p>

<h1 align="center">ailloy</h1>

<p align="center">Build Rust tools with AI, without locking your users to one vendor</p>

<p align="center">
  <a href="https://github.com/mklab-se/ailloy/actions/workflows/ci.yml"><img src="https://github.com/mklab-se/ailloy/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://crates.io/crates/ailloy"><img src="https://img.shields.io/crates/v/ailloy.svg" alt="crates.io"></a>
  <a href="https://github.com/mklab-se/ailloy/releases"><img src="https://img.shields.io/github/v/release/mklab-se/ailloy" alt="GitHub Release"></a>
  <a href="https://github.com/mklab-se/homebrew-tap"><img src="https://img.shields.io/badge/homebrew-tap-orange" alt="Homebrew"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT"></a>
</p>

<p align="center">
  <strong>ailloy 4</strong> is here: Microsoft-Decision for eval, and failover to the next
  node when one runs out of credits.<br>
  <a href="CHANGELOG.md"><strong>What's new</strong></a>
</p>

---

If you build Rust tools for other people, Ailloy is for you.

Build once. Let your users choose their AI.

Most teams adding AI to a Rust product face the same problem: you do not know what AI access your users have.
Some users have OpenAI API keys. Others only have Azure OpenAI or Foundry access. Others can only use locally installed agents like `claude`, `codex`, or `copilot`.

Ailloy solves that distribution problem.

You integrate one Rust library once, and your users can bring their own AI path through configuration.

## The Core Promise

- You add AI features once in Rust.
- Your users keep freedom to use the AI access they already have.
- You avoid re-implementing provider setup, auth flows, and selection UX in every new tool.

## What Ailloy Is

- **First: a Rust library for shipping AI-enabled tools to diverse users.**
  Ailloy helps you ship AI features when your users have different vendor access, security constraints, and account setups.

- **Second: an abstraction layer for AI interaction from Rust.**
  The main goal is not to hide SDK ergonomics just for convenience. The main goal is to avoid hard-coding one vendor SDK into your product when your users may need another.

- **Third: an optional standalone CLI.**
  The `ailloy` binary is useful for quick terminal prompts, scripting, and setting global configuration, but it is not the primary reason the project exists.

## Why Teams Adopt Ailloy

Imagine you are building a Rust diff tool and want AI to generate a plain-English explanation of file changes.

Without Ailloy, you either:

- implement and maintain multiple provider integrations yourself,
- build repeated node/config/auth UX in each new tool,
- or lock your users to one vendor.

With Ailloy, you integrate once and let users pick what they already have:

- OpenAI API key,
- Azure OpenAI or Foundry,
- Ollama or LM Studio,
- or a local agent CLI like Claude Code.

That means faster delivery for you, less vendor lock-in for your users, and reusable AI plumbing across all your Rust tools.

If you are building multiple Rust tools over time, this compounds quickly: integrate once, reuse everywhere.

## Library Quick Start (Primary)

Add Ailloy to your project without CLI dependencies:

```toml
[dependencies]
ailloy = { version = "5.0", default-features = false }
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
anyhow = "1"
```

Then call Ailloy from your app and let runtime config decide which provider is used:

### Async (recommended)

```rust
use ailloy::{Client, Message};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let response = client.chat(&[Message::user("Hello!")]).await?;
    println!("{}", response.content);
    Ok(())
}
```

### Blocking (sync)

```rust
use ailloy::blocking::Client;
use ailloy::Message;

fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let response = client.chat(&[Message::user("Hello!")])?;
    println!("{}", response.content);
    Ok(())
}
```

### Programmatic (no config file needed)

```rust
use ailloy::{Client, Message};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::openai("sk-...", "gpt-5.4-mini")?;
    let response = client.chat(&[Message::user("Hello!")]).await?;
    println!("{}", response.content);
    Ok(())
}
```

### Builder pattern

```rust
use ailloy::{Client, Message};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::builder()
        .anthropic()
        .api_key("sk-ant-...")
        .model("claude-sonnet-5")
        .build()?;
    let response = client.chat(&[Message::user("Hello!")]).await?;
    println!("{}", response.content);
    Ok(())
}
```

### Structured JSON output

Force the model to answer with JSON: a single object, or strict conformance to a JSON Schema:

```rust
use ailloy::{ChatOptions, Client, Message};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let options = ChatOptions::builder()
        .json_schema(
            "cities",
            serde_json::json!({
                "type": "object",
                "properties": {
                    "cities": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["cities"]
            }),
        )
        .build();
    let response = client
        .chat_with(&[Message::user("List three Swedish cities")], &options)
        .await?;
    println!("{}", response.content); // valid JSON
    Ok(())
}
```

Use `.json()` instead of `.json_schema(...)` when any single JSON object will do. Structured output is native on OpenAI, Azure OpenAI, Microsoft Foundry, Ollama, and Vertex AI (`response_format` / `response_schema`), and prompted on Anthropic.

### Image generation

```rust
use ailloy::Client;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let image = client.generate_image("A sunset over the ocean").await?;
    std::fs::write("sunset.png", &image.data)?;
    println!("{}x{} {}", image.width, image.height, image.format);
    Ok(())
}
```

`gpt-image-2` is supported on OpenAI, Azure OpenAI, and Microsoft Foundry, with a
full parameter surface: `output_format` (png/jpeg/webp), `compression`, `n`
(1-10 variants), `background` (transparent/opaque/auto), `moderation`,
`input_fidelity`, and `reference_images`/`mask` for image edits (switches to
the edits endpoint automatically). Microsoft's own `MAI-Image-2.x` family on
Foundry is supported too: deployments whose name contains `MAI-Image` are sent to
the dedicated `/mai/v1/images/*` endpoints, with `size` mapped to width/height
(each at least 768px), PNG-only output, up to five PNG/JPEG reference images for
edits, and `n` served as one request per image. Usage reporting is normalized
regardless of which token-count vocabulary the model returns:

```rust
use ailloy::{Client, ImageFormat, ImageOptions};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let options = ImageOptions::builder()
        .quality("high")
        .output_format(ImageFormat::Png)
        .n(2)
        .build();
    let images = client.generate_images_with("A sunset over the ocean", &options).await?;
    for (i, image) in images.iter().enumerate() {
        std::fs::write(format!("sunset-{i}.png"), &image.data)?;
    }
    Ok(())
}
```

`Client::generate_image_with` is deprecated in favor of `generate_images_with`
(some models return multiple variants); see `MIGRATION.md`.

### Video generation

Generate short video clips with Sora (`sora-2`) on Azure OpenAI or Microsoft
Foundry:

```rust
use ailloy::Client;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let videos = client.generate_video("A drone shot over a coastal cliff at sunrise").await?;
    std::fs::write("clip.mp4", &videos[0].data)?;
    Ok(())
}
```

Under the hood this drives the OpenAI-style Videos API
(`POST/GET/DELETE {base}/openai/v1/videos`). Sizes are model-dependent (e.g.
`720x1280`, `1280x720`) and clip duration is commonly 4, 8, or 12 seconds.
`--variants` is implemented as N parallel video creations. The generation
manual-control methods `Client::create_video_job`, `get_video_job`,
`download_video`, and `delete_video_job` are available, and
`generate_video_with_progress` takes a callback invoked on every status
transition. Video artifacts expire ~24h after completion. From the CLI:

```bash
ailloy video "A drone shot over a coastal cliff at sunrise"
ailloy video "Logo animation" -o logo.mp4 --size 1280x720 --seconds 8
ailloy "A cat playing piano" -o cat.mp4   # chat -o routing also generates video
```

### Chat attachments

Attach images, PDFs, or text files to a chat message; the media type is
inferred from the file extension:

```rust
use ailloy::{Client, Message};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let client = Client::from_config()?;
    let message = Message::user_with_attachments(
        "What's in this image?",
        &[PathBuf::from("screenshot.png")],
    )?;
    let response = client.chat(&[message]).await?;
    println!("{}", response.content);
    Ok(())
}
```

From the CLI: `ailloy chat "What's in this image?" --attach screenshot.png`
(repeatable, works in single-shot, stdin, and interactive modes). Provider
support and the full attachment-mapping table are in `MIGRATION.md`.

## Optional CLI (Secondary)

If you want a terminal workflow or scripting support, install the CLI:

```bash
# Homebrew (macOS/Linux)
brew install mklab-se/tap/ailloy

# Cargo
cargo install ailloy

# Cargo binstall (pre-built binary)
cargo binstall ailloy
```

`cargo install` builds from source; on Windows that needs NASM and CMake on `PATH` (see
[INSTALL.md](INSTALL.md#cargo)). `cargo binstall` and Homebrew skip that by using a pre-built binary.

Configure your nodes:

```bash
ailloy ai config
```

That shows your nodes and a numbered menu: add, edit, remove, set a default, discover, test. Every
question is a plain line answered with typed text and Enter, so it works the same in bash, zsh,
fish, PowerShell and over SSH. Or go straight to what you want:

```bash
# Everything in one command, no questions
ailloy ai config add anthropic --model claude-sonnet-5-5
ailloy ai config add azure-openai --endpoint https://my.openai.azure.com \
  --deployment gpt-6.1 --auth azure-cli --alias fast --default chat

# Guided: asks for whatever you leave out
ailloy ai config add
ailloy ai config add azure-openai      # can find your deployments with the Azure CLI

# Find everything you already have access to (Azure CLI login, Ollama, local agents, API keys
# in the environment) and pick what to add
ailloy ai config discover

# Change and remove
ailloy ai config edit fast --deployment gpt-6.1-sol --set chat.max_tokens=2000
ailloy ai config edit fast             # walks every field, Enter keeps a value
ailloy ai config remove fast
```

In scripts nothing is ever asked: a missing value is an error that names the flag. API keys are
never flag values, pipe them in with `--key-stdin`.

Use it directly:

```bash
ailloy "Explain the Rust borrow checker in one sentence"
ailloy "A sunset over the ocean" -o sunset.png
ailloy chat "List three Swedish cities as JSON" --json
```

## Evaluate (typed questions)

`ailloy eval` asks typed questions about any input and turns the answers into script-friendly exit codes, built for integration tests of AI-powered tools. Traditional assertions cannot check non-deterministic output; a judge can. Three question types: yes/no, choice and score. Every answer carries measured probabilities and a confidence. Eval needs a decision model: TypeSafe Jev or Microsoft-Decision on Microsoft Foundry (chat models do not answer eval).

```bash
# Yes/no: exit 0 when p(yes) >= threshold (default 0.5)
my-tool ask "Summarize the incident report" | ailloy eval \
  --yes-no "Does it mention the outage start time and the root cause?"
ailloy eval "$out" --yes-no "Is the tone polite?" --threshold 0.8

# Choice: exit 1 unless the answer is one of --expect
ailloy eval -f ticket.txt --choice "Which team should handle this?" \
  --option billing="payments, refunds" --option technical="bugs, outages" \
  --option other --expect billing

# Score: levels run lowest first; exit 1 when outside --min/--max
ailloy eval "$reply" --score "How frustrated is the customer?" \
  --level Calm --level Frustrated --level "Very angry" --max 1.0

# Several questions over one input, JSON out
ailloy eval -f ticket.txt --questions checks.yaml --json

# Images: judge a photo, or find where something is in it (box: TypeSafe Jev 1.14+ only)
ailloy eval --attach door.jpg --yes-no 'Is there a person in `image`?'
ailloy eval --attach kitchen.jpg --box 'the coffee mug in `image`'
```

A questions file (YAML or JSON; batch output follows the file's order):

```yaml
questions:
  mentions_order:
    yes_no: "Does the output mention the order id?"
    yes_means: "The order id appears verbatim"   # optional
    threshold: 0.8
  team:
    choice: "Which team should handle this?"
    options: { billing: "payments, refunds", technical: "bugs, outages", other: null }
    expect: [billing]
  frustration:
    score: "How frustrated is the customer?"
    levels: [Calm, Frustrated, Very angry]
    max: 1.0
    min_confidence: 0.6
```

Options: input as an argument, `--file`, stdin, or `--attach` images (PNG/JPEG; one image is `image` in the state, several are `images`); `--long-context` for documents beyond TypeSafe's default 64k-token limit; `--context` for background; `--node` to pick the judge (otherwise `defaults.eval`; there is no fallback to a chat node); `--min-confidence` to flag shaky answers; `--json` for structured output. Exit codes: `0` pass, `1` a gate failed, `2` usage or config error, `3` provider error, `4` gates passed but an answer is below the confidence floor. See `examples/eval.sh` for the full pattern.

**Threshold guidance.** Answers vary slightly between runs. Jev is mostly identical run to run (TypeSafe's cookbook measured a std dev of 0 to about 0.008). Keep gates away from typical values. All questions go in one request, so batching is free.

### TypeSafe Jev

The `typesafe` provider (TypeSafe Jev) is eval-only and gives calibrated probabilities, with all questions in one request:

```bash
export TYPESAFE_API_KEY=...
ailloy ai config        # add a node, pick TypeSafe: model jev-latest and env auth TYPESAFE_API_KEY are prefilled
```

or in `config.yaml`:

```yaml
nodes:
  typesafe/jev-latest:
    provider: typesafe
    model: jev-latest
    auth: { env: TYPESAFE_API_KEY }
    capabilities: [eval]
defaults:
  eval: typesafe/jev-latest
```

### Microsoft-Decision on Microsoft Foundry

A `microsoft-foundry` node whose `model` is a [Microsoft-Decision](https://learn.microsoft.com/azure/foundry/foundry-models/how-to/use-foundry-models-microsoft-decision) deployment (for example `Decision-1.1`, model `Microsoft-Decision-1.1`) answers eval with the same question types and measured probabilities. It uses the node's usual Azure auth (`az` CLI or API key):

```yaml
nodes:
  microsoft-foundry/Decision-1.1:
    provider: microsoft-foundry
    model: Decision-1.1
    endpoint: https://<resource>.services.ai.azure.com
    auth: { azure_cli: true }
    capabilities: [eval]
defaults:
  eval: microsoft-foundry/Decision-1.1
```

Images work as they do on Jev. Box questions and `--long-context` are TypeSafe-only and are rejected before anything is sent.

From Rust:

```rust
use ailloy::{Client, Question, Questions};

let mut questions = Questions::new();
questions.insert("urgent".into(), Question::yes_no("Does the customer need a response today?"));
let client = Client::for_capability("eval")?;
let response = client.eval(ticket_text, &questions).await?;
for (id, answer) in &response.answers {
    println!("{id}: confidence {:.2}", answer.confidence());
}
```

Images and box questions go through `EvalOptions`:

```rust
use ailloy::{EvalImage, EvalOptions, Question, Questions};

let photo = EvalImage::from_path("kitchen.jpg")?;
let state = serde_json::json!({ "photo": photo.reference() });
let mut questions = Questions::new();
questions.insert("mug".into(), Question::bounding_box("the coffee mug in `photo`"));
let response = client
    .eval_with(state, &questions, &EvalOptions::new().image(photo))
    .await?;
let mug = response.answers["mug"].as_box().unwrap(); // top/bottom/left/right, 0..1
```

TypeSafe calls images and box questions "Dreamer-ready" (the format can still change). Microsoft-Decision nodes accept images but not box questions.

See `examples/eval.rs` for the other question types.

### Telling failures apart

`ailloy::error_kind(&err)` classifies any error ailloy returns, so a tool can tell the user what to do instead of showing a provider message:

```rust
use ailloy::{ErrorKind, error_kind};

match client.eval(state, &questions).await {
    Ok(answers) => { /* ... */ }
    Err(e) => match error_kind(&e) {
        ErrorKind::QuotaExhausted => { /* out of credits: top up */ }
        ErrorKind::Auth => { /* key missing, invalid or revoked */ }
        ErrorKind::RateLimited | ErrorKind::Unavailable => { /* try again later */ }
        _ => { /* bad request, network, other */ }
    },
}
```

Out-of-credit responses differ per provider (OpenAI answers 429 `insufficient_quota`, Anthropic 400 "credit balance is too low", others 402); ailloy maps them all to `QuotaExhausted`, separate from an ordinary rate limit.

## Providers

| Provider | Kind | Chat | Stream | Images | Video | Auth |
|----------|------|:----:|:------:|:------:|:-----:|------|
| OpenAI | `openai` | yes | yes | DALL-E, gpt-image-2 | n/a | API key |
| Anthropic | `anthropic` | yes | yes | n/a | n/a | API key |
| Azure OpenAI | `azure-openai` | yes | yes | yes (gpt-image-2) | Sora | API key / `az` CLI |
| Microsoft Foundry | `microsoft-foundry` | yes | yes | yes (gpt-image-2, MAI-Image) | Sora | API key / `az` CLI |
| Google Vertex AI | `vertex-ai` | yes | yes | Imagen | n/a | `gcloud` CLI |
| Ollama | `ollama` | yes | yes | n/a | n/a | None |
| LM Studio | `openai` | yes | yes | n/a | n/a | None |
| Local Agent | `local-agent` | yes | yes | n/a | n/a | None |
| TypeSafe | `typesafe` | no (eval only) | no | no | no | API key (`TYPESAFE_API_KEY`) |

**LM Studio** uses the OpenAI-compatible API (`http://localhost:1234` by default). **Local Agent** delegates to CLI tools installed on your system: `claude`, `codex`, or `copilot`.

**Azure OpenAI and Microsoft Foundry** default to the unified `/openai/v1/` endpoint surface, so no dated `api-version` is needed, and the `model` field is your deployment name. Nodes that set an explicit `api_version` in config keep using the legacy dated endpoints. Video (Sora) uses the OpenAI-style `/openai/v1/videos` endpoints, following the same rule: no `?api-version` on the v1 surface, appended only for dated nodes.

Chat, image, and video attachments/mapping also vary by provider. See the provider support table in `MIGRATION.md` for exactly which providers accept image/PDF/text attachments.

## Configuration

Ailloy stores its configuration at `~/.config/ailloy/config.yaml`:

```yaml
nodes:
  openai/gpt-5.4-mini:
    provider: openai
    model: gpt-5.4-mini
    auth:
      env: OPENAI_API_KEY
    capabilities: [chat, image]

  anthropic/claude-sonnet-5:
    provider: anthropic
    model: claude-sonnet-5
    auth:
      keychain: true
    capabilities: [chat]

  ollama/llama3.2:
    provider: ollama
    model: llama3.2
    endpoint: http://localhost:11434
    capabilities: [chat]

  lm-studio/qwen3.5:
    provider: openai
    model: qwen3.5
    endpoint: http://localhost:1234
    capabilities: [chat]

  openai/gpt-image-2:
    provider: openai
    model: gpt-image-2
    auth:
      env: OPENAI_API_KEY
    capabilities: [image]
    defaults:
      image.quality: high
      image.format: png

defaults:
  chat: openai/gpt-5.4-mini
  image: openai/gpt-image-2
```

### API keys in the OS keychain

Instead of environment variables or inline keys, store API keys in the operating system keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service):

```bash
ailloy ai config set-key openai/gpt-5.4-mini   # prompts for the key, stores it securely
```

This switches the node's auth to `keychain: true`, so the key never touches the config file. Keys are stored under service `ailloy` with the node ID as account. Keychain support is behind the `keychain` feature (enabled by default).

### Managed identity (inside Azure)

A tool running in Azure (Container Apps, App Service, Functions, a VM) can reach Azure OpenAI and
Microsoft Foundry with the managed identity of the resource it runs on, with no key and no `az`:

```yaml
nodes:
  microsoft-foundry/Decision-1.1:
    provider: microsoft-foundry
    model: Decision-1.1
    endpoint: https://<resource>.services.ai.azure.com
    auth: { managed_identity: true }
    capabilities: [eval]
```

A user-assigned identity is picked by its client id in `AZURE_CLIENT_ID` (as the Azure SDKs do);
without it the system-assigned identity is used. The identity needs the "Cognitive Services User"
role on the resource. Tokens are cached until five minutes before they expire. Outside Azure the
token request fails with a message saying so.

### Local project config

Create `.ailloy.yaml` in your project root to override or add nodes for that project. Local config is used instead of global config (nodes and defaults merge; consents are global-only).

### Failover

Give a capability a fallback order, and a request moves to the next node when
the current one is out of credits, refuses the credentials (or its key is
missing), is rate limited or unavailable after retries, can't be reached, or
can't serve that request (a box question on Microsoft-Decision, say). A
malformed request is not retried elsewhere, since every node would refuse it.

```yaml
defaults:
  eval: typesafe/jev-latest
fallbacks:
  eval: [microsoft-foundry/Decision-1.1]
```

```bash
ailloy ai config set fallbacks.eval microsoft-foundry/Decision-1.1   # comma-separate several
```

- Works for chat, image, video and eval through `Client::for_capability` (and
  `Client::from_config` for chat), and for `ailloy eval` without `--node`. An
  explicitly chosen node (`Client::with_node`, `--node`) never fails over.
- **Embeddings never fail over**: vectors from different models don't mix.
- A node out of credits or refusing the credentials is skipped for the rest of
  the client's life; rate limits and outages are retried on the next request.
- Streaming chat fails over only before the stream starts. Video job handles
  (`create_video_job` and friends) stay on the default node, since a job id
  belongs to the node that made it; `generate_video*` fails over.
- You hear about it: `Client::on_failover(|notice| ...)` (otherwise a
  `tracing` warning), `Client::served_node()` says who answered, and the CLI
  prints `failover: ... used ...` on stderr. When every node fails, the error
  names each node's reason and keeps the last one's `ErrorKind`.
- `fallbacks` is its own key so tools on older ailloy versions sharing this
  file keep reading it (they ignore it; saving config from one drops it).
- Thresholds tuned on one decision model don't carry over exactly to another;
  check your gates against the fallback too.

### Per-node default parameters

Each node can carry its own defaults for tunable request parameters: `defaults:`
under a node in YAML (`AiNode.node_defaults` in Rust), keyed by capability, e.g.
`image.quality`, `image.format`, `video.seconds`, `chat.temperature`,
`embedding.dimensions`. Resolution order is explicit call options > node
defaults > provider defaults, so passing an explicit `ImageOptions`/`ChatOptions`
always wins. The full set of recognized keys, their value shapes, and which
providers accept them live in `src/params.rs`. Set them with
`ailloy ai config edit <node> --set image.quality=high` and remove them with `--unset image.quality`.

### Cost estimates

The CLI prints an estimated cost after every call (`Cost: ≈ $0.0059`) and a
running total in interactive chat (`/cost`, and on exit). Prices come from a
built-in table of public list prices, overridable per node with
`chat.price_input`/`chat.price_output` (USD per 1M tokens), `image.price_*`,
`embedding.price_input` and `video.price_second`. In Rust:

```rust
use ailloy::config::Capability;
use ailloy::pricing::{format_usd, price_for_node};

if let (Some(price), Some(usage)) = (price_for_node(&node, &Capability::Chat), &response.usage) {
    if let Some(usd) = price.cost_of(usage) {
        println!("this call cost about {}", format_usd(usd));
    }
}
```

It is an estimate (list prices, no discounts or cached-input rates), not an invoice.

## CLI Commands

| Command | Description |
|---------|-------------|
| `ailloy <message>` | Send a message (shorthand for `ailloy chat`) |
| `ailloy chat <message>` | Send a message to the configured AI node |
| `ailloy chat -i` | Interactive conversation mode |
| `ailloy chat <message> --attach FILE` | Attach an image/PDF/text file (repeatable) |
| `ailloy image <prompt>` | Generate an image |
| `ailloy video <prompt>` | Generate a video (sora-2, Azure OpenAI / Microsoft Foundry) |
| `ailloy embed <text>` | Generate embeddings |
| `ailloy eval <input> --yes-no <question>` | Typed evaluation: yes/no, choice, score (exit 0 pass, 1 fail, 4 unsure) |
| `ailloy ai` | Show AI status (includes model retirement warnings) |
| `ailloy ai config` | Configure nodes from a numbered menu |
| `ailloy ai config add [provider]` | Add a node, from flags or by answering questions |
| `ailloy ai config edit <node>` | Change a node, from flags or by answering questions |
| `ailloy ai config remove <node>` | Remove a node (`--yes` skips the question) |
| `ailloy ai config discover` | Find models you have access to and pick which to add |
| `ailloy ai config list` | List configured AI nodes |
| `ailloy ai config set-key <id>` | Store a node's API key in the OS keychain |
| `ailloy ai config show [node]` | Show a node, or the whole configuration |
| `ailloy ai config default <capability> <node>` | Set the default node for a capability |
| `ailloy ai test` | Test AI connectivity |
| `ailloy ai test --all` | Ping every configured node with latency (exit 1 on failures) |
| `ailloy ai enable` / `disable` | Toggle AI features |
| `ailloy completion <shell>` | Generate shell completions |
| `ailloy version` | Show version and banner |

### Options

```bash
ailloy "message" --node ollama/llama3.2  # Use a specific node
ailloy "message" --system "Be brief"     # Set a system prompt
ailloy "message" --stream                # Stream response tokens (always on in -i mode)
ailloy "message" --max-tokens 100        # Limit response length
ailloy "message" --temperature 0.7       # Control randomness
ailloy "message" --json                  # Force a single JSON object response
ailloy "message" --schema out.json       # Force response to match a JSON Schema file
ailloy "message" -o response.txt         # Save response to file
ailloy "message" -o image.png            # Generate an image
ailloy "message" -o clip.mp4             # Generate a video
ailloy "message" -o diagram.svg          # Generate SVG via chat
ailloy "message" --attach screenshot.png # Attach a file (repeatable)
echo "prompt" | ailloy                   # Pipe input via stdin
ailloy "message" --raw                   # Raw output (no newline, no metadata)
ailloy -v chat "message"                 # Debug logging
ailloy -q chat "message"                 # Quiet mode
```

## Feature Flags

Ailloy uses feature flags to keep the library lean:

| Feature | Default | Description |
|---------|---------|-------------|
| `cli` | Yes | CLI binary and all dependencies (clap, clap_complete, colored, rpassword, etc.) |
| `keychain` | Yes | OS keychain storage for API keys (keyring) |
| `config-tui` | No* | Node configuration (menu, add, edit, remove, discover), status display, enable/disable (colored, rpassword) |

\* `config-tui` is automatically included when `cli` is enabled. It is named after the full-screen dashboard it held before 5.0.

Library users should disable default features. To offer node configuration in your own tool without the full CLI:

```toml
ailloy = { version = "5.0", default-features = false, features = ["config-tui"] }
```

For a pure library with no terminal dependencies:

```toml
ailloy = { version = "5.0", default-features = false }
```

Add `keychain` to either of the above to read `auth: keychain` nodes without the CLI:

```toml
ailloy = { version = "5.0", default-features = false, features = ["keychain"] }
```

## Development

```bash
cargo build                              # Build everything
cargo build --no-default-features --lib  # Build library only
cargo test                               # Run tests
cargo clippy --all-targets -- -D warnings  # Lint (zero warnings)
cargo fmt --all -- --check               # Format check
cargo run -- chat "hello"                # Run the CLI
```

## Releasing

Releases are driven by the [`/release`](.claude/skills/release/SKILL.md) skill (run it in Claude
Code with `major`, `minor`, or `patch`). It updates the toolchain and dependencies, runs the CI
gates, bumps the version, updates the changelog, then commits, pushes, and tags `vX.Y.Z`. Pushing
the tag triggers `.github/workflows/release.yml`, which:

1. Re-runs the full CI suite
2. Builds [auditable](https://github.com/rust-secure-code/cargo-auditable) binaries for Linux, macOS
   (Intel + ARM), and Windows, with a CycloneDX SBOM per target
3. Creates a GitHub Release with the archives and SBOMs (see
   [INSTALL.md](INSTALL.md#software-bill-of-materials-sbom) for how to read them)
4. Publishes `ailloy` to crates.io
5. Updates the Homebrew formula in [`mklab-se/homebrew-tap`](https://github.com/mklab-se/homebrew-tap)

### Required secrets

| Secret | Where | Purpose |
| --- | --- | --- |
| `CARGO_REGISTRY_TOKEN` | Environment **`crates-io`** | Publish to crates.io |
| `HOMEBREW_TAP_TOKEN` | Repository secret | Push the formula to the tap |

## Folder-local configuration

Drop a `.ailloy.yaml` in a repository and it becomes the complete ailloy
configuration for everything run inside, so different projects can use different
providers, models, and defaults. The **closest** file (walking up from the
working directory) wins; folders without one fall back to the machine-wide
config. Add `extends: global` to merge with the global config instead of
replacing it. Tool consents always come from the global config.

```bash
ailloy ai config init-local          # starter file (replaces global here)
ailloy ai config init-local --extends-global
ailloy ai status                     # shows which config file is active
```

## Upgrading from 1.x

Ailloy 2.0 changes `Message.content` from a plain `String` to a `MessageContent`
enum (to support attachments) and deprecates `generate_image_with` /
`ImageOptionsBuilder::style` in favor of their multi-image/gpt-image
replacements. Message *construction* (`Message::user(..)` etc.) is unaffected;
code that *reads* `.content` as a string needs a one-line change. See
[`MIGRATION.md`](MIGRATION.md) for the full guide.

## License

MIT
