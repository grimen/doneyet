{
  description = "doneyet — watch a CI/CD run, exit when it's done";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
      in
      {
        devShells.default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            rust-analyzer
            cargo-nextest
            cargo-deny
            just
            gh
            typos
            taplo
            cargo-shear
            nixpkgs-fmt
            lefthook
            cocogitto
            gitleaks
            cargo-llvm-cov
          ] ++ lib.optionals stdenv.hostPlatform.isLinux [
            procps
          ];
          LLVM_COV = "${pkgs.lib.getBin pkgs.rustc.llvmPackages.llvm}/bin/llvm-cov";
          LLVM_PROFDATA = "${pkgs.lib.getBin pkgs.rustc.llvmPackages.llvm}/bin/llvm-profdata";
          shellHook = ''
            lefthook install >/dev/null 2>&1 || true
          '';
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };

        formatter = pkgs.nixpkgs-fmt;
      });
}
