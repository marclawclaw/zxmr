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
    phi_monero_wallet_core_module = {
      url = "github:marclawclaw/logos-monero-wallet-core-module/d3317d8beadf138665ed7d6d7623fa9da1a4ec33";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    lez_core = {
      url = "github:logos-blockchain/logos-execution-zone-module/5abb440364b73549b4c1787f6a3affd9f654f629";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    # The Monero light client's module: relaying, attestation reads and
    # inclusion evidence, which this module calls for its proofs.
    monero_attestation_module = {
      # v0.3.17: pushing goes on after a kill. Its commit, as it has no release tag yet.
      url = "github:marclawclaw/logos-monero-attestation/368653aebc73e23b4b68ce8186d1064e132ebe98?dir=module";
      inputs.logos-module-builder.follows = "logos-module-builder";
      inputs.monero_node_module.follows = "monero_node_module";
      inputs.lez_core.follows = "lez_core";
    };
    # monero_node_module's own dependency, which it does not publish (below).
    tor_module.follows = "monero_node_module/tor_module";
  };

  outputs = inputs@{ self, logos-module-builder, ... }:
    let
      module = logos-module-builder.lib.mkLogosModule {
        src = ./.;
        configFile = ./metadata.json;
        flakeInputs = inputs;
      };
      lib = logos-module-builder.inputs.nixpkgs.lib;
      # monero_node_module's flake publishes no `config`, so a flake that
      # bundles this module with its dependencies (Basecamp's launcher, as
      # `nix run ./ui` does) cannot see that it needs tor_module, and leaves
      # it out. Name it with this module's dependencies, for bundling only:
      # metadata.json lists what this module calls.
      withTor = c: c // { dependencies = (c.dependencies or [ ]) ++ [ "tor_module" ]; };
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
        inputs.tor_module.packages.${system}.install-portable
        inputs.phi_monero_wallet_core_module.packages.${system}.install-portable
        inputs.monero_attestation_module.packages.${system}.install-portable
        inputs.lez_core.packages.${system}.install-portable
      ];
      e2e = system: {
        e2e = tree "zxmr-e2e-modules" ([ module.packages.${system}.install-portable ] ++ deps system) system;
        e2e-deps = tree "zxmr-e2e-deps" (deps system) system;
      };
    in
    module // {
      configFor = lib.mapAttrs (_: withTor) module.configFor;
      packages = lib.mapAttrs
        (system: pkgs: pkgs // lib.optionalAttrs (lib.hasSuffix "-linux" system) (e2e system))
        module.packages;
    };
}
