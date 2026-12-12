{
  description = "zxmr_module: the zXMR bridge client as a Logos core module.";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder";
    # Dependencies: only their contracts are consumed, for the typed clients.
    monero_node_module = {
      url = "github:logos-co/logos-monero-node-module";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    # marclawclaw's fork: the transaction key, received outputs, signed key
    # images and spend-key signatures (logos-co/logos-monero-wallet-core-module#25).
    monero_wallet_core_module = {
      url = "github:marclawclaw/logos-monero-wallet-core-module/fa82d5b065f188af329ee153bc4e2acfb0222d7b";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    lez_core = {
      url = "github:logos-blockchain/logos-execution-zone-module/5abb440364b73549b4c1787f6a3affd9f654f629";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
  };

  outputs = inputs@{ self, logos-module-builder, ... }:
    let
      module = logos-module-builder.lib.mkLogosModule {
        src = ./.;
        configFile = ./metadata.json;
        flakeInputs = inputs;
      };
      lib = logos-module-builder.inputs.nixpkgs.lib;
      # `e2e`: this module and every module it loads with, each as its
      # portable install (`modules/<name>/`), all built against this
      # builder, for a portable logosctl's `modules_dirs` (e2e/logosctl.sh).
      # `e2e-deps` is the same without this module: CI caches the two apart.
      tree = name: installs: system:
        logos-module-builder.inputs.nixpkgs.legacyPackages.${system}.runCommand name { } ''
          mkdir -p $out/modules
          ${lib.concatMapStrings (i: "cp -r ${i}/modules/. $out/modules/\n") installs}
        '';
      deps = system: [
        inputs.monero_node_module.packages.${system}.install-portable
        inputs.monero_node_module.inputs.tor_module.packages.${system}.install-portable
        inputs.monero_wallet_core_module.packages.${system}.install-portable
        inputs.lez_core.packages.${system}.install-portable
      ];
      e2e = system: {
        e2e = tree "zxmr-e2e-modules" ([ module.packages.${system}.install-portable ] ++ deps system) system;
        e2e-deps = tree "zxmr-e2e-deps" (deps system) system;
      };
    in
    module // {
      packages = lib.mapAttrs
        (system: pkgs: pkgs // lib.optionalAttrs (lib.hasSuffix "-linux" system) (e2e system))
        module.packages;
    };
}
