<script lang="ts">
  import { onMount } from "svelte";
  import {
    listTokens,
    createToken,
    deleteToken,
    type TokenResponse,
    type CreatedTokenResponse,
  } from "~/api";
  import { keychainStoreCommand, claudeAddCommand } from "~/lib/mcpSetup";

  let tokens = $state<TokenResponse[]>([]);
  let loading = $state(true);
  let error = $state<string | null>(null);
  let name = $state("");
  let creating = $state(false);
  let created = $state<CreatedTokenResponse | null>(null);

  const endpoint = `${window.location.origin}/mcp`;
  const storeCommand = keychainStoreCommand();
  const addCommand = claudeAddCommand(endpoint);
  let copiedWhat = $state<string | null>(null);

  function message(err: unknown, fallback: string): string {
    return err instanceof Error ? err.message : fallback;
  }

  async function load() {
    try {
      tokens = await listTokens();
      error = null;
    } catch (err) {
      error = message(err, "Could not load tokens");
    } finally {
      loading = false;
    }
  }

  async function handleCreate() {
    const trimmed = name.trim();
    if (!trimmed) return;
    creating = true;
    error = null;
    try {
      created = await createToken({ name: trimmed });
      name = "";
      copiedWhat = null;
      await load();
    } catch (err) {
      error = message(err, "Could not create token");
    } finally {
      creating = false;
    }
  }

  async function handleRevoke(token: TokenResponse) {
    error = null;
    try {
      await deleteToken(token.id);
      if (created?.id === token.id) created = null;
      await load();
    } catch (err) {
      error = message(err, "Could not revoke token");
    }
  }

  async function copy(what: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copiedWhat = what;
    } catch {
      copiedWhat = null;
    }
  }

  function formatDate(iso: string | null): string {
    return iso ? new Date(iso).toLocaleDateString() : "";
  }

  onMount(load);
</script>

<div class="bg-surface-raised rounded-lg p-4">
  <h2 class="text-sm font-medium text-text-secondary mb-3 uppercase tracking-wider">
    Claude Access
  </h2>
  <p class="text-sm text-text-secondary mb-3">
    Let Claude Code on your computer search this inventory (read-only). Each token works only
    for search, only for your current group, and only from your home network or Tailscale.
  </p>

  {#if error}
    <div class="p-3 bg-danger/10 text-danger rounded-lg text-sm mb-3">{error}</div>
  {/if}

  {#if created}
    <div class="p-3 bg-primary/10 rounded-lg text-sm mb-3 space-y-2">
      <p class="font-medium">
        Token "{created.name}" created. Copy it now: it won't be shown again.
      </p>
      {#snippet copyable(what: string, text: string)}
        <div class="flex gap-2 items-start">
          <pre
            class="flex-1 min-w-0 bg-surface p-2 rounded text-xs whitespace-pre-wrap break-all select-all">{text}</pre>
          <button
            onclick={() => copy(what, text)}
            class="px-3 py-2 bg-surface hover:bg-surface-hover rounded-lg min-h-[44px] shrink-0"
          >
            {copiedWhat === what ? "Copied" : "Copy"}
          </button>
        </div>
      {/snippet}
      <p class="text-text-secondary">Token:</p>
      {@render copyable("token", created.token)}
      <p class="text-text-secondary">
        On your Mac, store it in the keychain (paste the token when asked for the password):
      </p>
      {@render copyable("store", storeCommand)}
      <p class="text-text-secondary">Then add StoreIT to Claude Code:</p>
      {@render copyable("add", addCommand)}
      <button
        onclick={() => (created = null)}
        class="px-3 py-2 hover:bg-surface-hover rounded-lg min-h-[44px]"
      >
        Done
      </button>
    </div>
  {/if}

  {#if loading}
    <p class="text-sm text-text-secondary">Loading…</p>
  {:else if tokens.length > 0}
    <ul class="space-y-1 mb-3">
      {#each tokens as token (token.id)}
        <li class="flex items-center justify-between py-1 gap-2">
          <div class="min-w-0">
            <div class="truncate">{token.name}</div>
            <div class="text-xs text-text-secondary">
              {token.last_used_at ? `Last used ${formatDate(token.last_used_at)}` : "Never used"}
              {#if token.expires_at}· expires {formatDate(token.expires_at)}{/if}
            </div>
          </div>
          <button
            onclick={() => handleRevoke(token)}
            aria-label={`Revoke ${token.name}`}
            class="px-3 py-2 text-danger hover:bg-danger/10 rounded-lg min-h-[44px] shrink-0"
          >
            Revoke
          </button>
        </li>
      {/each}
    </ul>
  {/if}

  <form
    class="flex gap-2"
    onsubmit={(e) => {
      e.preventDefault();
      handleCreate();
    }}
  >
    <label class="sr-only" for="token-name">Token name</label>
    <input
      id="token-name"
      bind:value={name}
      maxlength="100"
      placeholder="e.g. MacBook Claude Code"
      class="flex-1 min-w-0 px-3 py-2 bg-surface rounded-lg min-h-[44px]"
    />
    <button
      type="submit"
      disabled={creating || !name.trim()}
      class="px-3 py-2 bg-primary text-white rounded-lg min-h-[44px] disabled:opacity-50"
    >
      Create token
    </button>
  </form>
</div>
