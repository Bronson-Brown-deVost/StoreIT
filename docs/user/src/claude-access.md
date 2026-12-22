# Claude Access (MCP)

StoreIT can let Claude Code on your computer search your inventory, so you can ask a Claude session things like "where are my M2 washers?". It uses MCP (Model Context Protocol) and is **read-only**: Claude can search and read entries, but cannot add, change, move or delete anything, and cannot run AI identification.

## What Claude can do

Two tools are available:

- **search_inventory**: finds items, containers and locations by name, description, aliases and keywords. Each result shows where it is stored, for example `Garage > Shelf 2 > Hardware box`.
- **get_item**: the full entry for one item: description, category, quantity, material, color, condition and location.

## Setting it up (macOS)

1. In StoreIT, open **Settings → Claude Access**, type a name for the token (such as "MacBook Claude Code") and press **Create token**. The token is shown **once**.
2. Store it in your Mac's keychain. Run the first command shown, and paste the token when asked for the password:

   ```bash
   security add-generic-password -U -a "$USER" -s storeit-mcp -w
   ```

3. Add StoreIT to Claude Code by running the second command shown. It registers StoreIT for all your projects, and Claude Code reads the token from the keychain each time it connects, so the token is never written to a configuration file.
4. In Claude Code, run `/mcp` to check that `storeit` is connected, then ask away.

## Security

- **Tokens are read-only and per group.** A token sees only the group that was active when you created it, and only through the MCP endpoint (`/mcp`): the rest of the StoreIT API refuses it.
- **Only a hash is stored.** StoreIT keeps a SHA-256 hash of each token, not the token itself.
- **Tokens expire** after a year. Revoke one at any time in **Settings → Claude Access**. Removing a user, or removing them from the group, also disables their tokens.
- **Home network only (recommended).** Have your reverse proxy refuse `/mcp` from outside your home network and Tailscale. See [Deployment](./deployment.md#mcp-endpoint).
- Item names and descriptions are passed to Claude as data. Because the tools are read-only, a misleading description cannot make Claude change your inventory.

## Server configuration

`/mcp` checks the `Host` header of each request, as protection against DNS rebinding. Behind a reverse proxy, add your public hostname:

```bash
STOREIT_MCP_ALLOWED_HOSTS=storeit.example.com,localhost
```
