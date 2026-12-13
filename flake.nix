{
  description = "Little Arms: a native Linux desktop client for Rex";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      forAllSystems =
        f:
        nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
          system: f nixpkgs.legacyPackages.${system} self.packages.${system}
        );
    in
    {
      packages = forAllSystems (
        pkgs: _: rec {
          libghostty-vt = pkgs.callPackage ./packaging/nix/libghostty-vt.nix { };
          little-arms = pkgs.callPackage ./packaging/nix/package.nix { inherit libghostty-vt; };
          default = little-arms;
        }
      );

      apps = forAllSystems (
        _: packages: {
          default = {
            type = "app";
            program = nixpkgs.lib.getExe packages.little-arms;
          };
        }
      );

      devShells = forAllSystems (
        pkgs: packages: {
          default = pkgs.mkShell {
            inputsFrom = [ packages.little-arms ];
            packages = with pkgs; [
              zig_0_17
              clippy
              rustfmt
            ];
            shellHook = packages.little-arms.buildEnv;
          };
        }
      );
    };
}
