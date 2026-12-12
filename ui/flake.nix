{
  description = "zxmr_ui: the zXMR app for Logos Basecamp, a QML view over zxmr_module.";

  inputs = {
    # The core module this view calls, from this repository: its contract
    # (packages.lidl) is what the builder reads for the dependency.
    zxmr_module.url = "path:../module";
    logos-module-builder.follows = "zxmr_module/logos-module-builder";
    # The design system's QML, for the tests and screenshots only (Basecamp
    # ships its own): the revision logos-basecamp pins.
    logos-design-system = {
      url = "github:logos-co/logos-design-system/2c1c107c90eff1cee37d3949c86c63fce42f9e59";
      flake = false;
    };
  };

  outputs = inputs@{ logos-module-builder, logos-design-system, ... }:
    let
      module = logos-module-builder.lib.mkLogosQmlModule {
        src = ./.;
        configFile = ./metadata.json;
        flakeInputs = inputs;
      };
      lib = logos-module-builder.inputs.nixpkgs.lib;

      # The QML tests (tests/tst_zxmr.qml) and a PNG of every screen
      # (tests/Shots.qml), offscreen, from the fixture in place of
      # zxmr_module. Qt is the builder's, as Basecamp's.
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
          qmltestrunner -import ${logos-design-system}/src/qml -input tests/tst_zxmr.qml
          mkdir -p $out/gaps
          qml -I ${logos-design-system}/src/qml tests/Shots.qml -- $PWD/tests/fixtures/demo.json $out
        '';
      linux = lib.filterAttrs (system: _: lib.hasSuffix "-linux" system) module.packages;
    in
    module // {
      packages = lib.mapAttrs
        (system: pkgs: pkgs // lib.optionalAttrs (lib.hasSuffix "-linux" system) { screenshots = view system; })
        module.packages;
      checks = lib.mapAttrs
        (system: checks: checks // lib.optionalAttrs (linux ? ${system}) { view = view system; })
        module.checks;
    };
}
