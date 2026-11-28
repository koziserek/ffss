{
  description = "ffss: a file manager made of panes, in Rust";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      # The licence of ffss is not a free one, and nixpkgs builds such a
      # package only when told it may.
      forAll = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs {
        inherit system;
        config.allowUnfreePredicate = pkg: nixpkgs.lib.getName pkg == "ffss";
      }));
      build = pkgs:
        let
          lib = pkgs.lib;
          # eframe and winit open these at run time, so the program needs
          # them on the library path.
          runtimeLibs = lib.optionals pkgs.stdenv.hostPlatform.isLinux (with pkgs; [
            libGL
            libxkbcommon
            wayland
            vulkan-loader
            libx11
            libxcursor
            libxi
            libxrandr
          ]);
          ffss = pkgs.rustPlatform.buildRustPackage {
            pname = "ffss";
            version = (lib.importTOML ./crates/ffss-app/Cargo.toml).package.version;
            src = lib.cleanSource ./.;
            cargoLock.lockFile = ./Cargo.lock;
            nativeBuildInputs = with pkgs; [ pkg-config makeWrapper ];
            # ./check.sh runs the tests; here they would only run again.
            doCheck = false;
            # The menu entry and its icon; the window names the same app
            # id, so a Wayland desktop shows the icon on it too.
            postInstall = lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              install -Dm644 crates/ffss-app/assets/linux/ffss.desktop \
                $out/share/applications/ffss.desktop
              install -Dm644 crates/ffss-app/assets/icon/icon-256.png \
                $out/share/icons/hicolor/256x256/apps/ffss.png
            '';
            postFixup = lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              wrapProgram $out/bin/ffss-app \
                --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs}
            '';
            meta = {
              description = "File manager made of panes";
              homepage = "https://github.com/koziserek/ffss";
              license = {
                shortName = "ffss";
                fullName = "ffss, all rights reserved";
                free = false;
                redistributable = false;
              };
              mainProgram = "ffss-app";
            };
          };
        in { inherit ffss runtimeLibs; };
    in {
      packages = forAll (pkgs: { default = (build pkgs).ffss; });
      apps = forAll (pkgs: {
        default = { type = "app"; program = "${(build pkgs).ffss}/bin/ffss-app"; };
      });
      # Everything ./check.sh needs, and the libraries a window opens, so
      # that `cargo run -p ffss-app` works in it.
      devShells = forAll (pkgs:
        let b = build pkgs; in {
          default = pkgs.mkShell {
            inputsFrom = [ b.ffss ];
            packages = with pkgs; [ rustfmt clippy rust-analyzer ];
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath b.runtimeLibs;
          };
        });
    };
}
