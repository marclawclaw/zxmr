{
  description = "zxmr_ui: the zXMR app for Logos Basecamp, a QML view over zxmr_module, with a backend module that relays its calls and asks the Monero wallet app.";

  inputs = {
    # The core module this view calls, from this repository: its contract
    # (packages.lidl) is what the builder reads for the dependency.
    zxmr_module = {
      url = "path:../module";
      # One phi_monero_wallet_core_module in the app: the backend fork's (0.3.0,
      # which answers its spending calls to the backend alone), the one
      # zxmr_module pins on its own.
      inputs.phi_monero_wallet_core_module.follows = "phi_monero_wallet_backend/phi_monero_wallet_core_module";
    };
    logos-module-builder.follows = "zxmr_module/logos-module-builder";
    # The backend module prepares the deposit's payment here (prepare_send,
    # send_status, cancel_send) and reads wallet_status and list_wallets:
    # marclawclaw's fork, branch automation (automation_status and the duty
    # calls zxmr_module makes by name).
    phi_monero_wallet_backend = {
      url = "github:marclawclaw/logos-monero-wallet-backend/5d6f2ca6f61d59fdcb7b972843d8307ef719ba10";
      inputs.logos-module-builder.follows = "logos-module-builder";
      inputs.monero_node_module.follows = "zxmr_module/monero_node_module";
    };
    # The backend relays the view's calls to these (src/relay_logic.*): Basecamp
    # sandboxes a view that has a backend module, and the view reaches that
    # backend only. The same revisions zxmr_module pins.
    monero_attestation_module.follows = "zxmr_module/monero_attestation_module";
    monero_node_module.follows = "zxmr_module/monero_node_module";
    # And lez_core, for the account picker: the wallet's accounts and their
    # balances, read only.
    lez_core.follows = "zxmr_module/lez_core";
    # The LEZ wallet app, opened next to zXMR by `nix run`: zxmr_module signs
    # through lez_core, which signs with the wallet this app opens ("I already
    # have a wallet"). "φ LEZ App", our fork of 1.5.0 (tag v1.5.0; lez_core >= 0.8.0), on zxmr_module's lez_core.
    phi_lez_wallet_ui = {
      url = "github:marclawclaw/logos-execution-zone-wallet-ui/597ef3ef7cd211c7581e3dd90fa458618a1d6ed1";
      inputs.lez_core.follows = "zxmr_module/lez_core";
    };
    # The Monero wallet app, opened next to zXMR by `nix run`: it answers the
    # intents the backend raises (unlock, review_send, tx_key,
    # receive_address, accounts.manage, automate). marclawclaw's branch zxmr-intents-automate at
    # 5e98b67 (zxmr-intents-primary at f66b8fa is receive_address's `primary`, which the reserve
    # account's pick asks for; this adds monero.wallet.automate, which asks the person to let
    # zxmr_module use the reserve wallet in one review): its source only, built below on
    # this app's phi_monero_wallet_backend, so the run has one backend.
    phi_monero_wallet_ui = {
      url = "github:marclawclaw/logos-monero-wallet-ui/a9b03dc1101a62c6d26cd806436c43f867590312";
      flake = false;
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

  outputs = inputs@{ logos-module-builder, logos-design-system, phi_lez_wallet_ui, phi_monero_wallet_ui, ... }:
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
              ./src/pay_logic.h ./src/pay_logic.cpp ./src/payout_logic.h ./src/payout_logic.cpp ./src/relay_logic.h ./src/relay_logic.cpp ./src/vault_logic.h ./src/vault_logic.cpp ./src/read_logic.h ./src/read_logic.cpp ./src/open_logic.h ./src/open_logic.cpp ./src/job_logic.h ./src/job_logic.cpp ./src/select_logic.h ./src/select_logic.cpp ./src/token_logic.h ./src/token_logic.cpp ./src/grant_logic.h ./src/grant_logic.cpp ./src/setup_logic.h ./src/setup_logic.cpp ./src/time_logic.h ./src/time_logic.cpp ./src/zxmr_ui_backend.cpp ./tests/backend ./tests/fixtures/setup_states.json
            ];
          };
          nativeBuildInputs = [ pkgs.cmake pkgs.qt6.qtbase ];
          buildInputs = [ pkgs.qt6.qtbase ];
          # The zone database the time zone helper's test names zones from (src/time_logic.*).
          TZDIR = "${pkgs.tzdata}/share/zoneinfo";
          dontWrapQtApps = true;
          cmakeDir = "../tests/backend";
          doCheck = true;
          checkPhase = "QT_QPA_PLATFORM=offscreen ./pay_logic_test && QT_QPA_PLATFORM=offscreen ./payout_logic_test && QT_QPA_PLATFORM=offscreen ./relay_logic_test && QT_QPA_PLATFORM=offscreen ./vault_logic_test && QT_QPA_PLATFORM=offscreen ./read_logic_test && QT_QPA_PLATFORM=offscreen ./open_logic_test && QT_QPA_PLATFORM=offscreen ./job_logic_test && QT_QPA_PLATFORM=offscreen ./select_logic_test && QT_QPA_PLATFORM=offscreen ./token_logic_test && QT_QPA_PLATFORM=offscreen ./grant_logic_test && QT_QPA_PLATFORM=offscreen ./setup_logic_test && QT_QPA_PLATFORM=offscreen ./time_logic_test && QT_QPA_PLATFORM=offscreen ./dispatch_test";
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
          # A stop-the-world garbage collector. Qt 6.9.2's incremental one (the
          # default, in slices of a few ms between event-loop turns) corrupts
          # the JS heap under this suite's load: in about one run in six,
          # QV4::Chunk::sweep crashes (SIGSEGV at 0x21, or free(): invalid size)
          # destroying a dead ErrorObject or XMLHttpRequest wrapper whose
          # malloc'd member was already freed, in a different test each time.
          # The suite keeps the unmanaged heap above the collector's limit
          # (a 75 KB fixture parsed per test), which forces a running
          # collection to complete from inside an allocation. 0 turns the
          # slicing off. A test needs no frame budget.
          export QV4_GC_TIMELIMIT=0
          cp -r ${./.} src
          chmod -R u+w src
          cd src
          cat ${payLogic system}/pay-logic
          qmltestrunner -import ${logos-design-system}/src/qml -input tests/tst_zxmr.qml
          mkdir -p $out/gaps
          qml -I ${logos-design-system}/src/qml tests/Shots.qml -- $PWD/tests/fixtures/demo.json $out
        '';
      linux = lib.filterAttrs (system: _: lib.hasSuffix "-linux" system) module.packages;

      # The Monero wallet app, from its source, on this app's backend and so on its wallet core: the run
      # has one of each.
      moneroWalletUi = system:
        (logos-module-builder.lib.mkLogosQmlModule {
          src = phi_monero_wallet_ui;
          configFile = "${phi_monero_wallet_ui}/metadata.json";
          flakeInputs = {
            inherit logos-module-builder;
            inherit (inputs) phi_monero_wallet_backend monero_node_module logos-intents-module;
            phi_monero_wallet_core_module = inputs.phi_monero_wallet_backend.inputs.phi_monero_wallet_core_module;
          };
        }).packages.${system};

      # `nightly`: the portable package (.lgx) of every module zXMR needs that Logos's own catalogue does
      # not have, at the revisions this flake pins, for the nightly catalogue (.github/workflows/nightly.yml).
      # monero_node_module, tor_module and lez_core come from Logos's catalogue: Basecamp refuses anyone
      # else's build of them.
      nightly = system:
        logos-module-builder.inputs.nixpkgs.legacyPackages.${system}.runCommand "zxmr-nightly-lgx" { } ''
          mkdir -p $out
          ${lib.concatMapStrings (p: "cp ${p.lgx-portable}/*.lgx $out/\n") [
            module.packages.${system}
            inputs.zxmr_module.packages.${system}
            inputs.monero_attestation_module.packages.${system}
            inputs.phi_monero_wallet_backend.packages.${system}
            inputs.phi_monero_wallet_backend.inputs.phi_monero_wallet_core_module.packages.${system}
            (moneroWalletUi system)
            phi_lez_wallet_ui.packages.${system}
          ]}
        '';

      # `nix run`: Basecamp with zXMR, as the builder runs it, and the LEZ
      # and Monero wallet apps next to it (Basecamp's `--module`, repeatable).
      run = system:
        let pkgs = logos-module-builder.inputs.nixpkgs.legacyPackages.${system};
        in {
          type = "app";
          program = "${pkgs.writeShellScript "zxmr-basecamp" ''
            exec ${module.apps.${system}.default.program} \
              --module ${phi_lez_wallet_ui.packages.${system}.install} \
              --module ${(moneroWalletUi system).install} "$@"
          ''}";
        };
    in
    module // {
      apps = lib.mapAttrs
        (system: apps: apps // lib.optionalAttrs (lib.hasSuffix "-linux" system) { default = run system; })
        module.apps;
      packages = lib.mapAttrs
        (system: pkgs: pkgs // lib.optionalAttrs (lib.hasSuffix "-linux" system) { screenshots = view system; nightly = nightly system; })
        module.packages;
      checks = lib.mapAttrs
        (system: checks: checks // lib.optionalAttrs (linux ? ${system}) { view = view system; })
        module.checks;
    };
}
