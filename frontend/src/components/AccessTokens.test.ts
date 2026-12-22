import { render, screen, fireEvent, waitFor } from "@testing-library/svelte";
import AccessTokens from "./AccessTokens.svelte";

const listTokens = vi.fn();
const createToken = vi.fn();
const deleteToken = vi.fn();

vi.mock("~/api", () => ({
  listTokens: (...a: unknown[]) => listTokens(...a),
  createToken: (...a: unknown[]) => createToken(...a),
  deleteToken: (...a: unknown[]) => deleteToken(...a),
}));

const existing = {
  id: "tok-1",
  name: "Old laptop",
  created_at: "2026-12-01T10:00:00Z",
  expires_at: "2027-12-01T10:00:00Z",
  last_used_at: null,
};

beforeEach(() => {
  listTokens.mockReset().mockResolvedValue([existing]);
  createToken.mockReset();
  deleteToken.mockReset().mockResolvedValue(undefined);
});

describe("AccessTokens", () => {
  it("lists existing tokens without secrets", async () => {
    render(AccessTokens);
    expect(await screen.findByText("Old laptop")).toBeInTheDocument();
    expect(screen.getByText(/never used/i)).toBeInTheDocument();
  });

  it("creates a token and shows the secret and setup command once", async () => {
    createToken.mockResolvedValue({
      ...existing,
      id: "tok-2",
      name: "MacBook",
      token: "sit_secret123",
    });
    render(AccessTokens);
    await screen.findByText("Old laptop");

    await fireEvent.input(screen.getByLabelText(/token name/i), {
      target: { value: "MacBook" },
    });
    await fireEvent.click(screen.getByRole("button", { name: /create token/i }));

    expect(createToken).toHaveBeenCalledWith({ name: "MacBook" });
    expect(await screen.findByText(/sit_secret123/)).toBeInTheDocument();
    expect(screen.getByText(/claude mcp add/)).toBeInTheDocument();
    expect(screen.getByText(/won't be shown again/i)).toBeInTheDocument();
  });

  it("does not create a token without a name", async () => {
    render(AccessTokens);
    await screen.findByText("Old laptop");
    expect(screen.getByRole("button", { name: /create token/i })).toBeDisabled();
  });

  it("revokes a token", async () => {
    render(AccessTokens);
    await screen.findByText("Old laptop");
    listTokens.mockResolvedValue([]);

    await fireEvent.click(screen.getByRole("button", { name: /revoke old laptop/i }));

    expect(deleteToken).toHaveBeenCalledWith("tok-1");
    await waitFor(() => expect(screen.queryByText("Old laptop")).not.toBeInTheDocument());
  });

  it("shows an error when loading fails", async () => {
    listTokens.mockRejectedValue(new Error("boom"));
    render(AccessTokens);
    expect(await screen.findByText(/boom/)).toBeInTheDocument();
  });
});
