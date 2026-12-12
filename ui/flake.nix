{
  description = "zxmr_ui: the zXMR app for Logos Basecamp, a QML view over zxmr_module.";

  inputs = {
    # The core module this view calls, from this repository: its contract
    # (packages.lidl) is what the builder reads for the dependency.
    zxmr_module.url = "path:../module";
    logos-module-builder.follows = "zxmr_module/logos-module-builder";
  };

  outputs = inputs@{ logos-module-builder, ... }:
    logos-module-builder.lib.mkLogosQmlModule {
      src = ./.;
      configFile = ./metadata.json;
      flakeInputs = inputs;
    };
}
