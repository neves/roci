{
  description = "Standalone Rust CLI for Oracle Cloud Infrastructure";
  inputs.nixpkgs.url = "https://releases.nixos.org/nixpkgs/nixpkgs-27.05pre1140914.5845f98838c9/nixexprs.tar.xz";
  inputs.nixpkgs-intel-darwin.url = "https://releases.nixos.org/nixpkgs/26.05-darwin/nixpkgs-darwin-26.05pre1020264.ec62a4a1d82c/nixexprs.tar.xz";

  outputs = { self, nixpkgs, nixpkgs-intel-darwin }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
    in {
      packages = nixpkgs.lib.genAttrs systems (system:
        let
          # Nixpkgs 26.05 is the last release that supports Intel macOS.
          source = if system == "x86_64-darwin" then nixpkgs-intel-darwin else nixpkgs;
          pkgs = source.legacyPackages.${system};
        in {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = "roci";
            inherit version;
            src = self;
            cargoLock.lockFile = ./Cargo.lock;

            # Parity opens loopback sockets and is verified by the Rust CI workflow.
            doCheck = false;
            postInstall = ''
              install -Dm644 data/NOTICE "$out/share/doc/roci/NOTICE"
              test "$("$out/bin/roci" --version)" = "${version}"
            '';
            meta.mainProgram = "roci";
          };
        });
    };
}
