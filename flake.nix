{
  description = "Rougarou Wayland desktop";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      forLinux =
        f:
        nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ] (
          system: f nixpkgs.legacyPackages.${system}
        );

      package = pkgs: pkgs.callPackage ./packaging/nix/package.nix { src = self; };
    in
    {
      packages = forLinux (pkgs: {
        rougarou = package pkgs;
        default = self.packages.${pkgs.stdenv.hostPlatform.system}.rougarou;
      });

      devShells = forLinux (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ self.packages.${pkgs.stdenv.hostPlatform.system}.rougarou ];
          packages = with pkgs; [
            cargo
            rustc
            nixfmt
          ];
        };
      });

      checks = forLinux (pkgs: {
        inherit (self.packages.${pkgs.stdenv.hostPlatform.system}) rougarou;
      });

      nixosModules.default = import ./packaging/nix/module.nix { inherit package; };
    };
}
