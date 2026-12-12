{
  description = "zxmr_ui: the zXMR app for Logos Basecamp, a QML view over zxmr_module, with a backend module that relays its calls and asks the Monero wallet app.";

  inputs = {
    # The core module this view calls, from this repository: its contract
    # (packages.lidl) is what the builder reads for the dependency.
    zxmr_module = {
      url = "path:../module";
      # One monero_wallet_core_module in the app: the backend fork's (0.0.2,
      # which adds the password-free calls its automation serves), a
      # superset of the 0.0.1 zxmr_module pins on its own.
      inputs.monero_wallet_core_module.follows = "monero_wallet_backend/monero_wallet_core_module";
    };
    logos-module-builder.follows = "zxmr_module/logos-module-builder";
    # The backend module prepares the deposit's payment here (prepare_send,
    # send_status, cancel_send) and reads wallet_status and list_wallets:
    # marclawclaw's fork, branch automation (automation_status and the duty
    # calls zxmr_module makes by name).
    monero_wallet_backend = {
      url = "github:marclawclaw/logos-monero-wallet-backend/f453deb6d119bdc31aeb2e444049f95059e26a5d";
      inputs.logos-module-builder.follows = "logos-module-builder";
      inputs.monero_node_module.follows = "zxmr_module/monero_node_module";
    };
    # The backend relays the view's calls to these (src/relay_logic.*): Basecamp
    # sandboxes a view that has a backend module, and the view reaches that
    # backend only. The same revisions zxmr_module pins.
    monero_attestation_module.follows = "zxmr_module/monero_attestation_module";
    monero_node_module.follows = "zxmr_module/monero_node_module";
    # The LEZ wallet app, opened next to zXMR by `nix run`: zxmr_module signs
    # through lez_core, which signs with the wallet this app opens ("I already
    # have a wallet"). 1.4.1 (lez_core >= 0.8.0), on zxmr_module's lez_core.
    lez_wallet_ui = {
      url = "github:logos-blockchain/logos-execution-zone-wallet-ui/1e5362ec0679562e7a07f5542e2cd2dcfba7a013";
      inputs.lez_core.follows = "zxmr_module/lez_core";
    };
    # contracts/intents.lidl, for the backend's modules().bind_intents(): the
    # file only, so nothing of intents_module is built or bundled.
    logos-intents-module = {
      url = "github:logos-co/logos-intents-module/76b1901b9dd6d76991ba58c1bdae78708354a8b8";
      inputs.logos-module-builder.follows = "logos-module-builder";
    };
    # The design system's QML, for the tests and screenshots only (Basecamp
    # ships its own): the revision logos-basecamp pins.
    logos-design-system = {
      url = "github:logos-co/logos-design-system/2c1c107c90eff1cee37d3949c86c63fce42f9e59";
      flake = false;
    };
  };

  outputs = inputs@{ logos-module-builder, logos-design-system, lez_wallet_ui, ... }:
    let
      module = logos-module-builder.lib.mkLogosQmlModule {
        src = ./.;
        configFile = ./metadata.json;
        flakeInputs = inputs;
      };
      lib = logos-module-builder.inputs.nixpkgs.lib;

      # The backend's pay flow decisions (src/pay_logic.*) and the relay's
      # allow-list (src/relay_logic.*), with Qt Core alone: tests/backend.
      payLogic = system:
        let pkgs = logos-module-builder.inputs.nixpkgs.legacyPackages.${system};
        in pkgs.stdenv.mkDerivation {
          name = "zxmr-ui-pay-logic-test";
          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./src/pay_logic.h ./src/pay_logic.cpp ./src/relay_logic.h ./src/relay_logic.cpp ./tests/backend
            ];
          };
          nativeBuildInputs = [ pkgs.cmake pkgs.qt6.qtbase ];
          buildInputs = [ pkgs.qt6.qtbase ];
          dontWrapQtApps = true;
          cmakeDir = "../tests/backend";
          doCheck = true;
          checkPhase = "QT_QPA_PLATFORM=offscreen ./pay_logic_test && QT_QPA_PLATFORM=offscreen ./relay_logic_test";
          installPhase = "mkdir -p $out && echo passed > $out/pay-logic";
        };

      # The QML tests (tests/tst_zxmr.qml) and a PNG of every screen
      # (tests/Shots.qml), offscreen, from the fixture in place of
      # zxmr_module, once the backend's logic test passed. Qt is the
      # builder's, as Basecamp's.
      view = system:
        let
          pkgs = logos-module-builder.inputs.nixpkgs.legacyPackages.${system};
          qt = pkgs.qt6;
          fonts = pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; };
        in
        pkgs.runCommand "zxmr-ui-view" {
          nativeBuildInputs = [ qt.qtdeclarative ];
        } ''
          export HOME=$TMPDIR
          export QT_QPA_PLATFORM=offscreen QML_XHR_ALLOW_FILE_READ=1 FONTCONFIG_FILE=${fonts}
          export QML_IMPORT_PATH=${qt.qtdeclarative}/lib/qt-6/qml
          export QT_PLUGIN_PATH=${qt.qtbase}/lib/qt-6/plugins:${qt.qtsvg}/lib/qt-6/plugins:${qt.qtdeclarative}/lib/qt-6/plugins
          cp -r ${./.} src
          chmod -R u+w src
          cd src
          cat ${payLogic system}/pay-logic
          qmltestrunner -import ${logos-design-system}/src/qml -input tests/tst_zxmr.qml
          mkdir -p $out/gaps
          qml -I ${logos-design-system}/src/qml tests/Shots.qml -- $PWD/tests/fixtures/demo.json $out
        '';
      linux = lib.filterAttrs (system: _: lib.hasSuffix "-linux" system) module.packages;

      # `nix run`: Basecamp with zXMR, as the builder runs it, and the LEZ
      # wallet app next to it (Basecamp's `--module`, repeatable).
      run = system:
        let pkgs = logos-module-builder.inputs.nixpkgs.legacyPackages.${system};
        in {
          type = "app";
          program = "${pkgs.writeShellScript "zxmr-basecamp" ''
            exec ${module.apps.${system}.default.program} \
              --module ${lez_wallet_ui.packages.${system}.install} "$@"
          ''}";
        };
    in
    module // {
      apps = lib.mapAttrs
        (system: apps: apps // lib.optionalAttrs (lib.hasSuffix "-linux" system) { default = run system; })
        module.apps;
      packages = lib.mapAttrs
        (system: pkgs: pkgs // lib.optionalAttrs (lib.hasSuffix "-linux" system) { screenshots = view system; })
        module.packages;
      checks = lib.mapAttrs
        (system: checks: checks // lib.optionalAttrs (linux ? ${system}) { view = view system; })
        module.checks;
    };
}
