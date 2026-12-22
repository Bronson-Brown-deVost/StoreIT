# AI Integration

StoreIT uses Claude (Anthropic's AI) for item identification from photos.

## How It Works

The `POST /api/v1/identify` endpoint accepts a multipart photo upload. The server sends the image to Claude with a prompt asking it to identify the item and return structured metadata.

## Response Format

Claude returns JSON with:
- `name` — suggested item name
- `description` — what the item is
- `tags` — array of searchable keywords (color, material, category, etc.)

## Providers

### Anthropic API (Primary)

Direct HTTP calls to `https://api.anthropic.com/v1/messages` (`anthropic-version: 2026-10-21`; Rust has no official SDK) with the image as base64 input, downscaled first to ≤1568px. Configured via `STOREIT_ANTHROPIC_API_KEY`. The client (`crates/storeit-ai/src/anthropic.rs`):

- sends `output_config.effort` from `STOREIT_AI_EFFORT` (default `low`) and `max_tokens: 16000`, since thinking counts against it;
- on models that support it, sends `fallbacks: "default"` with the `server-side-fallback-2026-07-01` beta, so a safety-classifier refusal is retried on a fallback model inside the same call;
- reads only `text` blocks (current models also return `thinking` blocks), and turns `stop_reason` `refusal` or `max_tokens` into errors;
- retries 429, 5xx and 529 twice, honouring `retry-after`, with a 120 s timeout per request.

### Claude CLI (Fallback)

If no API key is set but the `claude` CLI binary is available, StoreIT shells out to it. The path is configurable via `STOREIT_CLAUDE_PATH`.

## Model Selection

The default model is `claude-opus-5-6`. Override with `STOREIT_AI_MODEL` for different quality/cost tradeoffs (for example `claude-haiku-5-5`, much cheaper). The same model is passed to the CLI backend.

Re-identify (`POST /identify/correct`, with the user's hint) uses `STOREIT_AI_ESCALATION_MODEL` (default `claude-fable-5-2`) on the API backend, because a first answer was not good enough; `none` keeps it on `STOREIT_AI_MODEL`. The CLI backend always uses `STOREIT_AI_MODEL`.

### Choosing models: `tools/identify-eval`

`eval.py` runs candidate models on a stratified sample of items from a live database, with the server's prompt and image preprocessing, and has a judge model grade the answers blind against each item's saved entry (with control answers to check the judge). `summarize.py` prints per-model accuracy, cost and latency. The run on 2026-12-22 (40 photos) gave: Opus 5.6 92% correct at 1.75¢ a photo; Sonnet 5.6 82–85% at 0.8¢; Haiku 5.5 and Opus 5.5 80% at 0.04¢ and 1.6¢. Three photos defeated every model, Fable 5.2 included; those need the user's hint.

## Graceful Degradation

If neither an API key nor CLI is available, the identify endpoint returns an error and the frontend falls back to manual item entry. All other features work normally without AI.
