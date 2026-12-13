# Development environment for rshell.
#
#   nix-shell            # enter a shell with the Rust toolchain
#   nix-shell --run 'cargo run'
#
# Needs a nixpkgs with Rust >= 1.91 (see `rust-version` in Cargo.toml),
# e.g. NixOS / nixpkgs 25.11 or newer.
{ pkgs ? import <nixpkgs> { } }:

pkgs.mkShell {
  # mkShell already provides a C compiler/linker, which rustc needs.
  packages = with pkgs; [
    cargo
    rustc
    clippy
    rustfmt
    rust-analyzer
  ];

  # Lets rust-analyzer find the standard library's source code.
  RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
}
