{
  description = "zxmr_module: the zXMR bridge client as a Logos core module.";

  inputs = {
    logos-module-builder.url = "github:logos-co/logos-module-builder";
    # Dependencies: only their contracts are consumed, for the typed clients.
    monero_node_module = {
      url = "github:logos-co/logos-monero-node-module";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    monero_wallet_core_module = {
      url = "github:logos-co/logos-monero-wallet-core-module";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    lez_core = {
      url = "github:logos-blockchain/logos-execution-zone-module";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
  };

  outputs = inputs@{ self, logos-module-builder, ... }:
    logos-module-builder.lib.mkLogosModule {
      src = ./.;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
