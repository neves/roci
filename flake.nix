{
  description = "Standalone Rust CLI for Oracle Cloud Infrastructure";
  inputs.nixpkgs.url = "https://releases.nixos.org/nixpkgs/nixpkgs-27.05pre1140914.5845f98838c9/nixexprs.tar.xz";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
    in {
      packages = nixpkgs.lib.genAttrs systems (system:
        let pkgs = nixpkgs.legacyPackages.${system};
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
