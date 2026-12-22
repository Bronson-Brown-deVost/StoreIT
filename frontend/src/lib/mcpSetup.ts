// Shell commands that connect Claude Code (macOS) to StoreIT's MCP endpoint
// with the access token kept in the login keychain, not in a config file.

/** Keychain item ("service") holding the token. */
export const KEYCHAIN_SERVICE = "storeit-mcp";

/** Quote a string as one POSIX shell word. */
export function shellQuote(s: string): string {
  return `'${s.replace(/'/g, "'\\''")}'`;
}

/**
 * Stores the token in the keychain. `-w` comes last with no value, so
 * `security` prompts for it: the token never reaches shell history.
 */
export function keychainStoreCommand(): string {
  return `security add-generic-password -U -a "$USER" -s ${KEYCHAIN_SERVICE} -w`;
}

/**
 * Registers StoreIT with Claude Code for all projects. Claude Code runs the
 * `headersHelper` on each connection; it reads the token from the keychain.
 */
export function claudeAddCommand(endpoint: string): string {
  const helper = `printf '{"Authorization":"Bearer %s"}' "$(security find-generic-password -s ${KEYCHAIN_SERVICE} -w)"`;
  const config = JSON.stringify({ type: "http", url: endpoint, headersHelper: helper });
  return `claude mcp add-json --scope user storeit ${shellQuote(config)}`;
}
