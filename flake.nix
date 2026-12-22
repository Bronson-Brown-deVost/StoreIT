{
  description = "StoreIT development shell";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { nixpkgs, flake-utils, ... }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };
        # cargo-llvm-cov needs llvm-cov/llvm-profdata from the same LLVM that rustc uses.
        llvm = pkgs.rustc.llvmPackages.llvm;
      in {
        devShells.default = pkgs.mkShell {
          packages = [
            # Rust backend (crates/). Inside this shell the nix toolchain is used, so
            # rust-toolchain.toml (rustup) does not apply here.
            pkgs.cargo
            pkgs.rustc
            pkgs.rustfmt
            pkgs.clippy
            pkgs.rust-analyzer
            pkgs.sccache
            # `make dev-db` / `make prepare`: the offline query cache in .sqlx/ that lets
            # the compile-time-checked sqlx macros build without a live database.
            pkgs.sqlx-cli
            # `make coverage`
            pkgs.cargo-llvm-cov
            # `make docs`
            pkgs.mdbook
            # Frontend (frontend/) and Playwright tests (e2e/)
            pkgs.nodejs_22
          ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isDarwin [
            pkgs.libiconv
          ];

          LLVM_COV = "${llvm}/bin/llvm-cov";
          LLVM_PROFDATA = "${llvm}/bin/llvm-profdata";
          # Declared here so the build doesn't depend on ~/.cargo/config.toml.
          RUSTC_WRAPPER = "${pkgs.sccache}/bin/sccache";
        };
      });
}
