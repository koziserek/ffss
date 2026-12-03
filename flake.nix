{
  description = "ffss: a file manager made of panes, in Rust";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    # Rust as the Rust project builds it, with the standard library for
    # Apple silicon Macs, which nixpkgs' Rust on Linux does not have.
    rust-overlay = {
      url = "git+https://github.com/oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" "x86_64-darwin" "aarch64-darwin" ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f (import nixpkgs {
        inherit system;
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
              license = with lib.licenses; [ mit asl20 ];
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
        let
          b = build pkgs;
          # nixpkgs has cargo-zigbuild 0.23, which passes rustc's -Wl,-O1
          # on to zig. Zig 0.12 and newer ignore that setting and say so,
          # which rustc shows as a warning for every program it links.
          # 0.24 leaves the argument out. Drop this once nixpkgs has 0.24.
          cargo-zigbuild = pkgs.cargo-zigbuild.overrideAttrs (old: rec {
            version = "0.24.1";
            src = pkgs.fetchFromGitHub {
              owner = "rust-cross";
              repo = "cargo-zigbuild";
              tag = "v${version}";
              hash = "sha256-8kwrI0pPCfFoA9tEsle5X/BBtrHFcfw8cMvStHTYaz4=";
            };
            cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
              inherit src;
              hash = "sha256-pq09R4V0o99HvcnddaAkY4/0PUtMXL+BRg/nWvO+/GU=";
            };
            # One of its tests writes to the cache in the home folder.
            preCheck = (old.preCheck or "") + "export HOME=$TMPDIR\n";
          });
        in {
          default = pkgs.mkShell {
            inputsFrom = [ b.ffss ];
            packages = with pkgs; [ rustfmt clippy rust-analyzer ];
            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath b.runtimeLibs;
          };
          # For release-nix.sh: zig links the Linux build against an older
          # glibc than NixOS has, so it runs on other distributions, and
          # there are the tools to merge and package.
          release = pkgs.mkShell {
            packages = [ cargo-zigbuild ] ++ (with pkgs; [
              cargo rustc zig git gh jq zip xz gnutar
            ]);
          };
          # For release-flatpak.sh: flatpak-builder, the tool that lists the
          # crates for it, and the checks of the menu entry and metainfo.
          # Flatpak itself comes with the system, which runs its sandbox.
          flatpak = pkgs.mkShell {
            packages = with pkgs; [
              flatpak-builder flatpak-builder-tools appstream desktop-file-utils git gh gnupg
            ];
          };
          # For the macOS part of release-nix.sh, on Linux: Rust with the
          # standard library for Apple silicon, zig to link the program,
          # Apple's macOS SDK for the frameworks it links against (the
          # package nixpkgs builds its own apple-sdk from, which unpacks on
          # any system), and rcodesign to sign ffss.app without a Mac.
          macos = let
            rust = (rust-overlay.lib.mkRustBin { } pkgs).stable.latest.minimal.override {
              targets = [ "aarch64-apple-darwin" ];
            };
          in pkgs.mkShell {
            packages = [ rust cargo-zigbuild ] ++ (with pkgs; [ zig rcodesign ]);
            SDKROOT = "${pkgs.apple-sdk_27.src}";
            # The oldest macOS ffss runs on; Info.plist says the same.
            MACOSX_DEPLOYMENT_TARGET = "11.0";
          };
          # For android/build.sh: Rust with the standard library for
          # Android (arm64), the Android SDK and NDK from Google, which
          # nixpkgs hands out only once their licence is accepted (that is
          # said here, for these packages and no others), and Gradle with a
          # JDK for the package around the program. The NDK's clang
          # compiles the C in the program.
          android = let
            rust = (rust-overlay.lib.mkRustBin { } pkgs).stable.latest.minimal.override {
              targets = [ "aarch64-linux-android" ];
            };
            ndk = "27.2.12479018";
            sdk = ((import nixpkgs {
              system = pkgs.stdenv.hostPlatform.system;
              config = { allowUnfree = true; android_sdk.accept_license = true; };
            }).androidenv.composeAndroidPackages {
              platformVersions = [ "35" ];
              buildToolsVersions = [ "35.0.0" ];
              includeNDK = true;
              ndkVersions = [ ndk ];
            }).androidsdk;
          in pkgs.mkShell {
            packages = [ rust ] ++ (with pkgs; [ gradle_8 jdk17 ]);
            ANDROID_HOME = "${sdk}/libexec/android-sdk";
            ANDROID_NDK_HOME = "${sdk}/libexec/android-sdk/ndk/${ndk}";
            JAVA_HOME = "${pkgs.jdk17}";
          };
          # For the Windows part of release-nix.sh: nixpkgs' Rust that also
          # has the standard library for 64-bit Windows, and the MinGW C
          # compiler and linker, all from the binary cache. Nothing of
          # Windows (or rustup) is needed, and the program uses only DLLs
          # that come with Windows.
          windows = let
            win = pkgs.pkgsCross.mingwW64;
            cc = win.stdenv.cc;
            prefix = "${cc}/bin/${cc.targetPrefix}";
          in pkgs.mkShell {
            packages = [ pkgs.cargo win.buildPackages.rustc cc ];
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "${prefix}cc";
            CC_x86_64_pc_windows_gnu = "${prefix}cc";
            CXX_x86_64_pc_windows_gnu = "${prefix}c++";
            AR_x86_64_pc_windows_gnu = "${prefix}ar";
            # nixpkgs' MinGW threads through mcfgthread; Rust's standard
            # library asks for winpthreads.
            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L native=${win.windows.pthreads}/lib";
          };
        });
    };
}
