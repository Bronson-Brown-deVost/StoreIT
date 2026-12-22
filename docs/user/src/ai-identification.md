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

If the suggestion is wrong, type what the item is (even roughly) into the name field and press **Re-identify**. The photo is sent again with your hint, to a more capable model.

## Setup

Set the `STOREIT_ANTHROPIC_API_KEY` environment variable with a Claude API key. Create one in the Claude Console at [platform.claude.com/settings/keys](https://platform.claude.com/settings/keys). Usage is billed to that Console organization (Max, Ultra and Team plans include monthly API credits, which you claim on claude.ai under Settings → Billing).

```bash
STOREIT_ANTHROPIC_API_KEY=sk-ant-api03-...
```

Optionally, configure the models and effort:

```bash
STOREIT_AI_MODEL=claude-opus-5-6               # default
STOREIT_AI_EFFORT=low                          # default; low, medium, high, xhigh or max
STOREIT_AI_ESCALATION_MODEL=claude-fable-5-2   # default; model for Re-identify, "none" to use STOREIT_AI_MODEL
```

With the defaults, an identification costs about 2 cents and Re-identify a few cents. For much cheaper identification (about 0.05 cents, but wrong more often), use `STOREIT_AI_MODEL=claude-haiku-5-5`. Models that don't accept an effort setting (such as Claude Haiku 4.5) need `STOREIT_AI_EFFORT=none`.

## Without AI

If no API key is configured, AI identification is disabled. You can still add items manually with name, description, and tags. All other features work normally.

## Privacy

Photos are sent to the Claude API for identification only; Anthropic handles them under its API data-retention terms. Your inventory data stays on your server.
