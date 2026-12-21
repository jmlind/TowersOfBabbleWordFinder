{
  description = "Towers of Babble Word Finder: word finder web server for the game Towers of Babble";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          inherit (pkgs) lib;
          manifest = (lib.importTOML ./Cargo.toml).package;
          wordFinder = pkgs.rustPlatform.buildRustPackage {
            pname = "towers-of-babble-word-finder";
            inherit (manifest) version;

            # Only the files the build needs, so edits to README or flake.nix do not rebuild.
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [
                ./Cargo.toml
                ./Cargo.lock
                ./build.rs
                ./src
                ./game_data
                ./icon.ico
                ./outfit_font.ttf
              ];
            };

            cargoLock.lockFile = ./Cargo.lock;

            meta = {
              inherit (manifest) description;
              homepage = "https://github.com/jmlind/TowersOfBabbleWordFinder";
              license = lib.licenses.mit;
              mainProgram = "TowersOfBabbleWordFinder";
              platforms = systems;
            };
          };
        in
        {
          default = wordFinder;
          towers-of-babble-word-finder = wordFinder;
        }
      );

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = nixpkgs.lib.getExe self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
      });

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.default ];
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
            rust-analyzer
            nixfmt
          ];
          RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
        };
      });

      checks = forAllSystems (pkgs: {
        build = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt);
    };
}
