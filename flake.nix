{
  description = "SyncBeaver — keep two directories continuously in sync";

  outputs =
    { self, nixpkgs, ... }:
    let
      supportedSystems = [ "x86_64-linux" ];
      forAllSystems = nixpkgs.lib.genAttrs supportedSystems;
      forAllPkgs = f: forAllSystems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllPkgs (
        pkgs:
        let
          cargo = (builtins.fromTOML (builtins.readFile ./Cargo.toml));
        in
        {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = cargo.package.name;
            version = cargo.package.version;

            cargoLock = {
              lockFile = ./Cargo.lock;
            };
            src = ./.;
            preCheck = "export PATH=${pkgs.rsync + "/bin"}:${pkgs.openssh + "/bin"}:$PATH";
          };
        }
      );

      devShells = forAllPkgs (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            rsync
            openssh
          ];
        };
      });

      formatter = forAllPkgs (pkgs: pkgs.nixfmt);
    };
}
