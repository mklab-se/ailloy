# ailloy -- AI Agent Reference

## Overview

ailloy is a vendor-flexible AI integration library and CLI. It provides a
unified interface to multiple AI providers for chat, embeddings, and image
and video generation, with a node-based configuration system that makes
switching providers trivial.

## CLI Command Reference

### Chat

```
ailloy chat [MESSAGE] [OPTIONS]
```

Send a message to the configured AI provider.

| Flag | Description |
|------|-------------|
| `-n, --node <ID>` | Node to use (overrides default) |
| `-s, --system <PROMPT>` | System prompt |
| `--stream` | Stream response token by token |
| `--max-tokens <N>` | Maximum tokens to generate |
| `--temperature <F>` | Temperature (0.0-2.0) |
| `--json` | Force the response to be a single JSON object (script-friendly) |
| `--schema <FILE>` | Force the response to match a JSON Schema file (implies `--json`) |
| `-o, --output <FILE>` | Save response to file (image extensions trigger image gen, `.mp4` triggers video gen) |
| `-i, --interactive` | Interactive conversation mode |
| `--raw` | Output only raw model response |
| `--attach <FILE>` | Attach a file (image, pdf, or text), repeatable |

Reads from stdin when piped. Running `ailloy "message"` is shorthand for `ailloy chat "message"`.
`--attach` accepts images (png, jpg, jpeg, gif, webp), pdf, and text files (txt, md, csv, json,
yaml, yml, xml, html); the media type is inferred from the extension. In `-i`/`--interactive`
mode, `--attach` files are attached to the first user message only.

`--schema` documents are auto-patched with `additionalProperties: false` on every object node
(as required by OpenAI-family strict mode), so you don't need to hand-add it; explicit values you
set are preserved.

### Image

```
ailloy image [MESSAGE] [OPTIONS]
```

Generate an image from a text description.

| Flag | Description |
|------|-------------|
| `-n, --node <ID>` | Node to use for image generation |
| `-o, --output <FILE>` | Output file path (auto-generated if omitted) |
| `-i, --interactive` | AI helps describe the image |
| `--size <WxH>` | Image size (e.g. 1024x1024) |
| `--quality <Q>` | Image quality: `low`, `medium`, `high`, `auto` (gpt-image models), plus `xhigh` and `max` on gpt-image-2.5 and newer; DALL·E takes `hd`/`standard` |
| `--style <S>` | Image style (natural, vivid), DALL·E only, ignored by gpt-image models |
| `--format <F>` | Output image format (png, jpeg, webp) |
| `--compression <0-100>` | Compression level (only with `--format` jpeg or webp) |
| `--variants <1-10>` | Number of image variants to generate |
| `--background <B>` | Background transparency (transparent, opaque, auto) |
| `--moderation <M>` | Content moderation strictness (auto, low) |
| `--fidelity <F>` | How closely edits preserve details from reference images (high, low) |
| `--ref <FILE>` | Reference image to edit/compose from (repeatable); switches to the image-edits endpoint |
| `--mask <FILE>` | Mask image for inpainting (requires at least one `--ref` image) |
| `--raw` | No banner, no metadata |

With `--variants`, results are written as `name.png`, `name-2.png`, `name-3.png`, ...

### Video

```
ailloy video [MESSAGE] [OPTIONS]
```

Generate a video from a text description. Requires a node with the `video`
capability -- currently only Azure OpenAI and Microsoft Foundry nodes with a
Sora deployment support this.

| Flag | Description |
|------|-------------|
| `-n, --node <ID>` | Node to use for video generation |
| `-o, --output <FILE>` | Output file path (default: `ailloy-video-<timestamp>.mp4`) |
| `--size <WxH>` | Video size, e.g. 720x1280 or 1280x720 (model-dependent) |
| `--seconds <N>` | Clip duration in seconds (typically 4, 8, or 12 -- model-dependent) |
| `--variants <1-5>` | Number of video variants (each is a separate video creation) |
| `--raw` | Print only the output path(s), no banner or metadata |

Video generation drives the OpenAI-style Videos API
(`POST/GET/DELETE {base}/openai/v1/videos`) and is asynchronous: the CLI
creates the video(s), polls until they complete (or fail), and prints a status
line each time the status changes (queued -> in_progress -> completed). The
Videos API has no multi-variant field, so `--variants` issues N separate video
creations; results are written as `name.mp4`, `name-2.mp4`, `name-3.mp4`, ...
Video artifacts expire ~24h after completion.

```bash
ailloy video "A drone shot over a coastal cliff at sunrise"
ailloy video "Logo animation" -o logo.mp4 --size 1280x720 --seconds 8
```

Chat's `-o` routing also recognizes `.mp4` and delegates to video generation
with default options: `ailloy "A cat playing piano" -o cat.mp4`.

### Embed

```
ailloy embed [TEXT] [OPTIONS]
```

Generate embeddings from text using the default (or specified) embedding node.

| Flag | Description |
|------|-------------|
| `-n, --node <ID>` | Node to use for embedding (overrides default) |
| `--full` | Print the full vector as JSON |
| `--info` | Show embedding node metadata |
| `--azure-vectorizer <NAME>` | Print Azure AI Search vectorizer JSON for the embedding node |

### Eval (typed questions)

```
ailloy eval [INPUT] (--yes-no Q | --choice Q | --score Q | --box WHAT | --questions FILE) [OPTIONS]
```

Ask typed questions about the input with a decision model (TypeSafe Jev, or
Microsoft-Decision on Microsoft Foundry; chat models do not answer eval).
Built for scripts and integration tests. Exactly one of `--yes-no`, `--choice`, `--score`, `--box`
or `--questions` is required. Input comes from the positional argument,
`--file`, stdin, or `--attach` images (text is optional when an image is
attached).

| Flag | Description |
|------|-------------|
| `--yes-no <Q>` | Ask a yes/no question |
| `--yes-means <TEXT>` | What a yes means (with `--yes-no`) |
| `--no-means <TEXT>` | What a no means (with `--yes-no`) |
| `-t, --threshold <F>` | Pass when p(yes) >= threshold, 0.0-1.0 (default 0.5, with `--yes-no`) |
| `--choice <Q>` | Ask a choice question |
| `--option <KEY[=DESC]>` | A choice option, `key` or `key=description` (repeatable, 2-255) |
| `--expect <KEY>` | Pass only when the chosen option is one of these (repeatable) |
| `--score <Q>` | Ask a score question |
| `--level <TEXT>` | A score level, lowest first (repeatable, 2-10) |
| `--min <F>` | Fail when the score is below this |
| `--max <F>` | Fail when the score is above this |
| `--box <WHAT>` | Find where something is in an attached image; answers with a bounding box (TypeSafe Jev 1.14+ only) |
| `--questions <FILE>` | Read several questions from a file (YAML or JSON; output follows the file's order) |
| `--attach <FILE>` | Attach a PNG or JPEG image (repeatable). One image is `image` in the state, several are `images` |
| `--long-context` | Raise TypeSafe's context limits from 64k/32k to 262k tokens (slower, less accurate; TypeSafe nodes only) |
| `--min-confidence <F>` | Exit 4 when an answer's confidence is below this (0.0-1.0) |
| `-f, --file <FILE>` | Read the input to evaluate from a file |
| `--context <TEXT>` | Extra context for the judge (what produced the input, expectations) |
| `-n, --node <ID>` | Judge node (defaults to `defaults.eval`) |
| `--json` | Print the answers as JSON |

```bash
my-tool run | ailloy eval --yes-no "Does the output mention the order id?"
ailloy eval "$out" --yes-no "Is the tone polite?" --threshold 0.8
ailloy eval -f ticket.txt --choice "Which team should handle this?" \
  --option billing="payments, refunds" --option technical="bugs, outages" --expect billing
ailloy eval "$reply" --score "How frustrated is the customer?" \
  --level Calm --level Frustrated --level "Very angry" --max 1.0
ailloy eval -f ticket.txt --questions checks.yaml --json
ailloy eval --attach door.jpg --yes-no 'Is there a person in `image`?'
ailloy eval --attach kitchen.jpg --box 'the coffee mug in `image`'
```

Usage errors (exit 2): duplicate or empty option keys, more than 255 options,
score `--min` greater than `--max`, `--box` without `--attach`, an unreadable
or non-PNG/JPEG `--attach` file, an unknown `--node`, no judge configured, or a
missing API key.

After the answers, a dimmed line on stderr shows the tokens and the estimated
cost (Jev bills input tokens only, at $0.042 per 1M). `-q` or `--json` hides it.

#### Images and box questions

Attached images go into the state by reference: one image makes the state
`{"image": "<ref>"}` (plus `input` and `context` when given), several make
`{"images": ["<ref1>", "<ref2>"]}`. Refer to them in questions with backticks,
e.g. "Is the dog in `image` wearing a collar?".

- **TypeSafe nodes** send the images natively (TypeSafe's
  `TypeSafe-Danger-Zone-Images` opt-in, which ailloy adds for you). Each side
  must be 280 to 1568 px and each file at most 16 MiB; TypeSafe never resizes,
  so ailloy rejects images outside the limits with the fix. Images work on Jev
  1.13 and newer.
- **Microsoft-Decision nodes** send the images as they are, with no opt-in
  header; TypeSafe's size limits do not apply.
- **`--box`** (and `box:` in a questions file) returns `top`, `bottom`, `left`,
  `right` as fractions of the image's height and width, plus a confidence. It
  needs an image and a TypeSafe node on Jev 1.14 or newer; Microsoft-Decision
  nodes reject it before sending.
  A box always passes its gate; use `--min-confidence` to flag shaky ones.

TypeSafe labels images and box questions "Dreamer-ready": fine for prototypes,
and the request format can still change between releases.

```
PASS  box  top 0.47  bottom 0.51  left 0.48  right 0.52  confidence 0.96  (jev-1.14.0)
```

#### Long context

`--long-context` (or the node default `eval.long_context: "true"`) raises
TypeSafe's per-request and per-question limits to 262k tokens. It costs the
same per token but is slower and less accurate, so use it only for documents
that do not fit the default 64k/32k. TypeSafe nodes only: Microsoft-Decision
nodes reject it before sending.

#### Questions file

```yaml
questions:
  mentions_order:
    yes_no: "Does the output mention the order id?"
    yes_means: "The order id appears verbatim"   # optional
    no_means: "The order id is absent"            # optional
    threshold: 0.8
  team:
    choice: "Which team should handle this?"
    options: { billing: "payments, refunds", technical: "bugs, outages", other: null }
    expect: [billing]
  frustration:
    score: "How frustrated is the customer?"
    levels: [Calm, Frustrated, Very angry]
    min: 0.2
    max: 1.0
    min_confidence: 0.6
```

Each entry has exactly one of `yes_no`, `choice`, `score` or `box`. Other fields:
`yes_means`, `no_means`, `threshold` (yes/no); `options`, `expect` (choice);
`levels`, `min`, `max` (score); `min_confidence` (any, overrides the global
`--min-confidence`). All questions are sent in one evaluation.

#### Output

Text, one line per question (batches prefix each line with the question ID):

```
PASS  yes-no  p=0.93  confidence 0.86  (jev-1.13.0)
PASS  choice  billing  p=0.88  confidence 0.81  (jev-1.13.0)
        billing 0.88 · technical 0.12
FAIL  score  1.05 of 0..2 (Frustrated)  confidence 0.92  (jev-1.13.0)
```

Answers below the confidence floor are labelled `UNSURE`. A question the judge
did not answer shows `FAIL  no answer returned for question '<id>'`.

`--json`:

```json
{
  "model": "jev-1.13.0",
  "calibration": "measured",
  "pass": true,
  "answers": {
    "team": { "type": "choice", "choice": "billing",
              "probabilities": {"billing": 0.88, "technical": 0.12},
              "confidence": 0.81, "pass": true, "outcome": "pass" }
  },
  "usage": { "input_tokens": 318, "output_tokens": 34 }
}
```

Each answer has `type`, the answer fields, `confidence`, `normalized_score`
(score only), `pass` and `outcome` (`pass`, `fail` or `unsure`). A missing answer is
`{"pass": false, "outcome": "fail", "error": "no answer returned"}`.

#### Exit codes

| Code | Meaning |
|------|---------|
| 0 | every gate passed and every answer met its confidence floor |
| 1 | at least one gate failed (wins over 4) |
| 2 | usage or config error |
| 3 | provider error |
| 4 | gates passed, but an answer is below the confidence floor |

#### Judge nodes

`--node`, else `defaults.eval`, failing over along `fallbacks.eval` (see
Failover under Configuration); with neither, eval fails with a config error
(there is no fallback to a chat node). An explicit `--node` never fails over. Two kinds of node answer eval, both
with calibrated probabilities and all questions in one request:

- **TypeSafe** (`typesafe`, Jev):

```bash
export TYPESAFE_API_KEY=...
ailloy ai config     # add a TypeSafe node, or edit config.yaml:
```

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

- **Microsoft-Decision** (`microsoft-foundry` with a Microsoft-Decision
  deployment, e.g. `Decision-1.1` for model `Microsoft-Decision-1.1`), called at
  `{endpoint}/providers/microsoft/v1/systemone` with the node's usual Azure
  auth (`az` CLI token or API key). No box questions, no long context:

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

**Threshold guidance.** Answers vary slightly between runs. Jev is mostly
identical run to run (TypeSafe's cookbook measured a std dev of 0 to about
0.008). Keep gates away from typical values. Batching is free: all questions
go in one request.

### AI Management

```
ailloy ai                     # Show AI status
ailloy ai status              # Show AI status (same as above)
ailloy ai config              # Configure nodes from a numbered menu
ailloy ai config add [PROVIDER] [FLAGS]   # Add a node
ailloy ai config edit NODE [FLAGS]        # Change a node
ailloy ai config remove NODE [--yes]      # Remove a node
ailloy ai config discover     # Find models and pick which to add
ailloy ai config list         # List all configured nodes
ailloy ai config default CAPABILITY NODE  # Set default node
ailloy ai config show NODE    # Show node details
ailloy ai config show         # Show full configuration
ailloy ai config set KEY VAL  # Set a config value (dot notation)
ailloy ai config get KEY      # Get a config value
ailloy ai config unset KEY    # Remove a config value
ailloy ai config set-key ID   # Store a node's API key in the OS keychain
                              #   (switches the node's auth to keychain)
ailloy ai config reset        # Reset all configuration
ailloy ai test [MESSAGE]      # Test AI connectivity
ailloy ai test --all          # Ping every configured node (chat/embedding)
                              #   with latency; exit 1 if any node fails
ailloy ai enable              # Enable AI features
ailloy ai disable             # Disable AI features
ailloy ai skill               # Show skill setup guide
ailloy ai skill --emit        # Output skill markdown
ailloy ai skill --reference   # Output this reference
```

The old names `add-node`, `edit-node`, `delete-node`, `list-nodes`, `show-node` and
`set-default NODE --task CAPABILITY` still work. `delete-node` removes without asking.

#### Configuring nodes

All of these edit the **global** config. Questions are plain lines of text answered with typed
text and Enter, and only on a terminal. Without one, a missing value is an error (exit 1) naming
the flag, so scripts and agents should pass flags:

```bash
ailloy ai config add openai --model gpt-6.1
ailloy ai config add azure-openai --endpoint https://my.openai.azure.com --deployment gpt-6.1 \
  --auth azure-cli --alias fast --default chat
echo "$KEY" | ailloy ai config add openai --model gpt-6.1 --auth keychain --key-stdin
ailloy ai config edit fast --deployment gpt-6.1-sol --set chat.max_tokens=2000
ailloy ai config remove fast --yes
ailloy ai config discover --azure --resource my-resource --add-all
```

| Provider | Required | Optional | `--auth` (first is the default) |
|----------|----------|----------|---------------------------------|
| `openai` | `--model` | `--endpoint` | `env`, `keychain`, `api-key` |
| `anthropic` | `--model` | | `env`, `keychain`, `api-key` |
| `azure-openai` | `--endpoint`, `--deployment` | `--api-version` | `azure-cli`, `keychain`, `api-key`, `managed-identity` |
| `microsoft-foundry` | `--endpoint`, `--model` (the deployment's name) | `--api-version` | `azure-cli`, `keychain`, `api-key`, `managed-identity` |
| `vertex-ai` | `--project`, `--model` | `--location` | `gcloud-cli` |
| `ollama` | `--model` | `--endpoint` | |
| `local-agent` | `--binary claude\|codex\|copilot`, or a path to one | | |
| `typesafe` | | `--model`, `--endpoint` | `env`, `keychain`, `api-key` |

| Flag | Meaning |
|------|---------|
| `--alias NAME` | Short name for the node (`edit --no-alias` removes it) |
| `--capability CAP` | What the node can do, repeatable or comma-separated. Left out on `add`, it follows from the model name. On `edit` it replaces the list |
| `--default CAP` | Make it the default for a capability |
| `--set KEY=VALUE` | Set a default parameter (`edit --unset KEY` removes one) |
| `--key-stdin` | Read the API key from stdin. There is no flag that takes the key itself |
| `--force` | `add` only: replace a node that already exists |

Changing the model, deployment or agent renames the node. Defaults, fallbacks and a key in the OS
keychain follow. A new node becomes the default for its capabilities that have none yet.

`discover` looks for deployments through the Azure CLI's login (`--azure`, narrowed with
`--subscription` and `--resource`), local agents and Ollama models (`--local`), and API keys in
the environment (`--env`); everywhere when none is given. It lists what it finds and lets the user
pick. Without a terminal it only lists, or adds everything new with `--add-all`. Existing nodes
are never changed. The Azure CLI is used only after the user agreed to it once in a terminal.

### Global Flags

| Flag | Description |
|------|-------------|
| `-v` | Increase verbosity (`-vv` for trace) |
| `-q, --quiet` | Suppress non-essential output |
| `--no-color` | Disable colored output |

## Shell Completion

Two modes:

- **Static**: `ailloy completion <bash|zsh|fish|powershell>` writes a script
  covering commands, flag names, and known flag values (e.g. `image --quality`
  completes low/medium/high/auto/hd/standard).
- **Dynamic** (recommended): register ailloy's built-in completer so `--node`
  and node-id positionals (`ai config edit|remove|show|default|set-key`)
  complete from your configured nodes, each annotated with its provider and
  model. New nodes appear immediately, no regeneration:
  - zsh: `source <(COMPLETE=zsh ailloy)` in `~/.zshrc`
  - bash: `source <(COMPLETE=bash ailloy)` in `~/.bashrc`
  - PowerShell: see INSTALL.md
  - fish: `COMPLETE=fish ailloy | source`

See INSTALL.md for the full setup.

## Provider Types

| Provider | Chat | Stream | Embed | Image | Video | Auth |
|----------|------|--------|-------|-------|-------|------|
| `openai` | yes | yes | yes | yes | no | API key, keychain, or env (`OPENAI_API_KEY`) |
| `anthropic` | yes | yes | no | no | no | API key, keychain, or env (`ANTHROPIC_API_KEY`) |
| `azure-openai` | yes | yes | yes | yes | yes (Sora deployment) | API key, keychain, Azure CLI, or env |
| `microsoft-foundry` | yes | yes | yes | yes (any image deployment: gpt-image-2, MAI-Image, ...) | yes (Sora deployment) | API key, keychain, or Azure CLI |
| `vertex-ai` | yes | yes | yes | yes | no | gcloud CLI |
| `ollama` | yes | yes | yes | no | no | None (local) |
| `local-agent` | yes | yes | no | no | no | None (local binary: claude, codex, copilot) |

Azure OpenAI and Microsoft Foundry default to the unified `/openai/v1/`
endpoint surface (model field = deployment name). Set `api_version` on the
node to use the legacy dated endpoints instead. Video generation is only
available on Azure OpenAI and Microsoft Foundry nodes with a Sora deployment.

Microsoft's MAI image models (`MAI-Image-2.x`) on Foundry use their own
`/mai/v1/images/generations` and `/mai/v1/images/edits` endpoints, selected
automatically when the deployment name contains `MAI-Image` (a custom deployment
name without it is sent to the OpenAI-compatible surface and fails with HTTP 404).
They take `--size WxH` (each side at least 768px; at most 1536x1536 worth of
pixels for 2.6 models, 1024x1024 for 2.5), `--variants`, and up to five PNG/JPEG
`--ref` images. Output is always PNG; `--quality`, `--format jpeg`,
`--compression`, `--background`, `--moderation`, `--fidelity`, and `--mask` are
rejected with an error.

## Configuration

Config file: `~/.config/ailloy/config.yaml`
Local override: `.ailloy.yaml` in current or parent directory (merged with global).

### Structure

```yaml
nodes:
  openai/gpt-5.4-mini:
    provider: openai
    model: gpt-5.4-mini
    auth:
      env: OPENAI_API_KEY
    capabilities: [chat, image]
    alias: gpt

  anthropic/claude-sonnet-5:
    provider: anthropic
    model: claude-sonnet-5
    auth:
      keychain: true
    capabilities: [chat]
    alias: claude

  ollama/llama3:
    provider: ollama
    model: llama3
    endpoint: http://localhost:11434
    capabilities: [chat]

  microsoft-foundry/gpt-image-2:
    provider: microsoft-foundry
    model: gpt-image-2            # = deployment name on the v1 surface
    endpoint: https://myresource.services.ai.azure.com
    auth:
      azure_cli: true
    capabilities: [image]
    defaults:                     # per-node default parameters (see below)
      image.quality: low
      image.format: jpeg
      image.compression: "80"

defaults:
  chat: openai/gpt-5.4-mini
  image: microsoft-foundry/gpt-image-2

consents:
  azure-cli: true
```

### Failover

`fallbacks.<capability>` lists nodes tried in order when the default node is out
of credits, refuses credentials (or has no key), is rate limited or unavailable
after retries, is unreachable, or can't serve the request (box or long context
on Microsoft-Decision). Malformed requests are not retried elsewhere. Never for
`embedding`. Set with `ailloy ai config set fallbacks.eval a,b`; `ailloy ai
status` shows the order under each default (`then: ...`). Nodes out of credits
or refusing credentials are skipped for the rest of the run. The CLI prints
`failover: <node> (<reason>) failed; used <node>` on stderr (not with `-q`),
and the cost line prices the node that answered. Library: `Client::for_capability`
fails over; `Client::with_node` never does; `Client::on_failover` and
`Client::served_node` report it.

### Per-node default parameters

Each node may carry a `defaults:` map of parameter values that are applied
whenever a call does not set that parameter explicitly. Resolution order is
always: explicit flag/option > node default > provider default. Values are
strings in YAML. Set them with `ailloy ai config edit NODE --set image.quality=high`,
remove them with `--unset image.quality`, or edit the YAML directly.

| Key | Values | Applies to |
|-----|--------|------------|
| `image.size` | `WxH`, e.g. `1024x1024` | image |
| `image.quality` | `low`, `medium`, `high`, `xhigh`, `max`, `auto` (`xhigh`/`max` need gpt-image-2.5 or newer) | image |
| `image.format` | `png`, `jpeg` | image (OpenAI/Azure/Foundry) |
| `image.compression` | `0`–`100` (jpeg/webp only; auto-skipped when the effective format is png) | image (OpenAI/Azure/Foundry) |
| `image.background` | `transparent`, `opaque`, `auto` | image (OpenAI/Azure/Foundry) |
| `image.variants` | `1`–`10` | image |
| `video.size` | `WxH`, e.g. `1280x720` | video |
| `video.seconds` | `1`–`20` (API typically accepts 4/8/12) | video |
| `video.variants` | `1`–`5` | video |
| `chat.temperature` | `0`–`2` | chat |
| `chat.max_tokens` | positive integer | chat |
| `embedding.dimensions` | positive integer (legacy key `dimensions` also read) | embedding |
| `eval.long_context` | `true`, `false` (raise TypeSafe context limits to 262k tokens) | eval (TypeSafe) |
| `chat.price_input`, `chat.price_output` | USD per 1M tokens (cost estimate only, never sent) | chat, eval |
| `image.price_input`, `image.price_output` | USD per 1M tokens (cost estimate only, never sent) | image |
| `embedding.price_input` | USD per 1M tokens (cost estimate only, never sent) | embedding |
| `video.price_second` | USD per second of video (cost estimate only, never sent) | video |

### Cost estimates

After each call the CLI prints the token usage and an estimated cost, e.g.
`Tokens: 13 prompt + 196 completion = 209 total  Cost: ≈ $0.0059`
(video prints `Cost:` from the generated seconds). In interactive chat each
reply shows its cost and the running session total; `/cost` prints the total
so far, and the session total is printed on exit. `-q`/`--quiet` hides all of it.

Prices come from the node's `*.price_*` defaults first, then a built-in table of
public list prices (Azure Global Standard, short context, USD) for current
OpenAI-family, MAI-Image, embedding and Sora models. A model with no known price
shows `Cost: unknown` with the key to set; Ollama shows `$0 (local)`; local CLI
agents show no cost. Estimates ignore discounts, cached-input rates,
long-context surcharges and taxes, and price image-edit input images at the
text-input rate, so treat them as a guide rather than an invoice. Library users
get the same numbers from `ailloy::pricing::price_for_node(&node, &cap)` and
`Price::cost_of(&usage)`.

```yaml
  anthropic/claude-sonnet-5:
    provider: anthropic
    model: claude-sonnet-5
    defaults:
      chat.price_input: "3"     # USD per 1M input tokens
      chat.price_output: "15"   # USD per 1M output tokens
```

### Node ID Format

Node IDs follow the pattern `{provider}/{model}` (e.g., `openai/gpt-5.4-mini`,
`anthropic/claude-sonnet-5`). Each node can have an `alias` for shorthand
use (e.g., `--node gpt` instead of `--node openai/gpt-5.4-mini`).

### Auth Types

- `env` -- reads API key from a named environment variable (`env: OPENAI_API_KEY`)
- `api_key` -- stores API key directly in config (less secure)
- `keychain` -- reads API key from the OS keychain (service `ailloy`, account =
  node ID); store with `ailloy ai config set-key <node>`
- `azure_cli` -- uses `az` CLI for Azure authentication
- `managed_identity` -- uses the managed identity of the Azure resource the process runs on
- `gcloud_cli` -- uses `gcloud` CLI for Google Cloud authentication

## Common Workflows

### First-time setup

```bash
ailloy ai config discover # Find models you have access to and pick which to add
ailloy ai config add      # Add one by answering questions
ailloy ai config add anthropic --model claude-sonnet-5-5   # Or in one command
```

### Quick chat

```bash
ailloy "What is Rust?"                     # Default provider
ailloy chat "Explain monads" --node claude  # Specific node by alias
echo "Summarize this" | ailloy chat        # Pipe from stdin
ailloy chat "List 3 cities as JSON" --json  # Force JSON object output
ailloy chat "Extract the order" --schema order.schema.json  # Strict JSON Schema
```

### Judge output in scripts and tests

```bash
my-tool run | ailloy eval --yes-no "Does the output mention the order id?"   # exit 0/1/4
ailloy eval "$out" --yes-no "Is the tone polite?" --threshold 0.8 --json      # probability gate, JSON
ailloy eval -f in.txt --questions checks.yaml                                # several typed questions
```

### Store an API key in the OS keychain

```bash
ailloy ai config set-key openai/gpt-5.4-mini   # prompts for the key
```

### Image generation

```bash
ailloy image "A sunset over mountains"
ailloy image "Logo design" -o logo.png --size 1024x1024 --quality high
ailloy image "3 icon options" -o icon.png --variants 3        # icon.png, icon-2.png, icon-3.png
ailloy image "same scene at night" --ref day.png -o night.png # edit from a reference image
```

### Chat with attachments

```bash
ailloy chat "What animal is in this image?" --attach photo.jpg
ailloy chat "Summarize this report" --attach report.pdf --raw
```

### Embeddings

```bash
ailloy embed "text to embed"          # dimensions + preview
ailloy embed "text to embed" --full   # full vector as JSON
```

### Check status and test

```bash
ailloy ai status    # See configured nodes and defaults
ailloy ai test      # Send a test message to verify connectivity
```

### Switch providers

```bash
ailloy ai config default chat ollama/llama3
```
