import { shellQuote, keychainStoreCommand, claudeAddCommand, KEYCHAIN_SERVICE } from "./mcpSetup";

describe("shellQuote", () => {
  it("wraps in single quotes and escapes embedded ones", () => {
    expect(shellQuote("abc")).toBe("'abc'");
    expect(shellQuote("it's")).toBe("'it'\\''s'");
  });
});

describe("keychainStoreCommand", () => {
  it("prompts for the secret instead of taking it as an argument", () => {
    const cmd = keychainStoreCommand();
    expect(cmd).toContain(`-s ${KEYCHAIN_SERVICE}`);
    expect(cmd.trimEnd().endsWith("-w")).toBe(true);
    expect(cmd).not.toContain("sit_");
  });
});

describe("claudeAddCommand", () => {
  it("adds a user-scope HTTP server whose header comes from the keychain", () => {
    const cmd = claudeAddCommand("https://storeit.example.com/mcp");
    expect(cmd.startsWith("claude mcp add-json --scope user storeit '")).toBe(true);

    // Undo the shell quoting to recover the JSON argument.
    const quoted = cmd.slice("claude mcp add-json --scope user storeit ".length);
    const json = quoted.slice(1, -1).replace(/'\\''/g, "'");
    const config = JSON.parse(json);
    expect(config.type).toBe("http");
    expect(config.url).toBe("https://storeit.example.com/mcp");
    expect(config.headers).toBeUndefined();
    expect(config.headersHelper).toContain(
      `security find-generic-password -s ${KEYCHAIN_SERVICE} -w`,
    );
    expect(config.headersHelper).toContain("Authorization");
  });
});
