# Changelog

All notable changes to StoreIT are documented in this file.

## [Unreleased]

### Added
- Nix dev shell (`flake.nix`) with the full Rust, sqlx-cli and Node toolchain
- Read-only MCP endpoint (`/mcp`) so Claude Code can search the inventory: tools `search_inventory` (matches with their location path) and `get_item`. Authenticated with personal access tokens created under Settings → Claude Access (hashed, expiring, revocable, scoped to one group, refused by the REST API); setup keeps the token in the macOS keychain. `STOREIT_MCP_ALLOWED_HOSTS` sets the accepted `Host` values. Schema version 2 → 3 (new `api_tokens` table; backups unchanged)

### Changed
- Claude API backend brought up to date: API version `2026-10-21`, skips `thinking` blocks in responses (previously a parse error on current models), `max_tokens` 16000, effort setting (`STOREIT_AI_EFFORT`, default `low`), server-side refusal fallbacks, refusal / `max_tokens` errors, retries with `retry-after`, 120 s timeout, and large photos downscaled as on the CLI path
- Default model `claude-haiku-4-5-20251001` → `claude-opus-5-6` (best of six models tested on 40 inventory photos, ~1.75¢ a photo; see `tools/identify-eval`)
- Re-identify uses a stronger model, `STOREIT_AI_ESCALATION_MODEL` (default `claude-fable-5-2`)
- sqlx 0.8 → 0.9 (offline query cache in `.sqlx/` regenerated); minimum Rust is now 1.94
- Dependencies are optimised in dev builds (`[profile.dev.package."*"] opt-level = 2`)
- async-trait 0.1.89 → 0.1.92 (avoids clippy `double_must_use` errors on newer toolchains)

### Security
- `POST /api/v1/identify` and `/identify/correct` now require a signed-in user (401 otherwise); before, anyone who could reach the server could spend its Claude API credits

## [0.2.2] — 2026-12-22

### Fixed
- AI identification failed on large uploads (phone photos): images are now downscaled to ≤1568px WebP before being sent to the claude CLI
- The claude CLI backend ignored `STOREIT_AI_MODEL`; it now passes `--model`
- A duplicate key in Claude's JSON reply (e.g. two `category` fields) no longer causes a 500
- claude CLI errors now include its stdout, where it reports the real failure
- `claude_code` tests failed on Linux with ETXTBSY ("Text file busy")

## [0.2.1] — 2026-03-19

### Added
- OpenAPI endpoint descriptions for all 54 API routes in Swagger UI
- Pre-commit git hook (`.githooks/pre-commit`) that auto-fixes `cargo fmt` and `cargo clippy` issues
- Developer documentation for git hook setup

### Fixed
- `cargo fmt` formatting violations across 4 files
- `cargo clippy` warning: useless `.into()` conversion in image resizing
- CLAUDE.md: corrected outdated references to SolidJS (now Svelte 5), schema version 1 (now 2), and test file patterns

## [0.2.0] — 2026-03-18

### Added
- Three-tier photo sizes: original, large (~1200px), and thumbnail (~200px), each content-addressed
- `GET /photos/:id/large` endpoint for display-quality images
- Lightbox photo viewer with swipe navigation and zoom
- Service worker caching for all three photo sizes (`CacheFirst`)
- Schema version 2: `thumbnail_key` and `large_key` columns on `photos` table
- Photo rotation support (`POST /photos/:id/rotate`)

### Changed
- Thumbnails and large variants generated server-side on upload (WebP, lossy VP8)
- Storage keys are now content-addressable SHA-256 hashes with shard directories

## [0.1.0] — 2026-03-17

### Added
- Initial release
- Hierarchical inventory: Locations > Containers > Items with unlimited nesting
- AI-powered item identification via Anthropic API or Claude CLI
- NFC tag support for quick container/location access
- Full-text search (SQLite FTS5)
- Photo management with multipart upload
- Progressive Web App with offline support and service worker
- Authentication: OIDC (Authentik, Keycloak, etc.) and local username/password
- Admin panel: user/group management, backup/restore, settings
- Single-binary deployment with embedded frontend (`rust-embed`)
- `storeit-ctl` management tool (Python, stdlib only)
- Docker image with auto-upgrade on startup
