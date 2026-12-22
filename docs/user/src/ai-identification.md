# AI Identification

StoreIT can use Claude (Anthropic's AI) to automatically identify items from photos.

## How It Works

1. You take a photo of an item
2. The photo is sent to the Claude API
3. Claude analyzes the image and returns:
   - A suggested **name** for the item
   - A **description** of what it is
   - **Tags** for searchability (color, material, category, etc.)
4. You review and confirm or edit the suggestions

## Setup

Set the `STOREIT_ANTHROPIC_API_KEY` environment variable with a Claude API key. Create one in the Claude Console at [platform.claude.com/settings/keys](https://platform.claude.com/settings/keys). Usage is billed to that Console organization (Max, Ultra and Team plans include monthly API credits, which you claim on claude.ai under Settings → Billing).

```bash
STOREIT_ANTHROPIC_API_KEY=sk-ant-api03-...
```

Optionally, configure the model and effort:

```bash
STOREIT_AI_MODEL=claude-opus-5-5   # default
STOREIT_AI_EFFORT=low              # default; low, medium, high, xhigh or max
```

For cheaper identification, use `STOREIT_AI_MODEL=claude-haiku-5-5`. Models that don't accept an effort setting (such as Claude Haiku 4.5) need `STOREIT_AI_EFFORT=none`.

## Without AI

If no API key is configured, AI identification is disabled. You can still add items manually with name, description, and tags. All other features work normally.

## Privacy

Photos are sent to the Claude API for identification only; Anthropic handles them under its API data-retention terms. Your inventory data stays on your server.
