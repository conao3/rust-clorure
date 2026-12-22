{
  description = "Rust development environment for rust-clorure";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    let
      supportedSystems = nixpkgs.lib.unique (
        flake-utils.lib.defaultSystems ++ [ "aarch64-linux" "x86_64-darwin" ]
      );
    in
    flake-utils.lib.eachSystem supportedSystems (system:
      let
        pkgs = import nixpkgs {
          inherit system;
        };
        lib = pkgs.lib;
        src = lib.cleanSourceWith {
          src = ./.;
          filter = path: type:
            let
              baseName = builtins.baseNameOf (toString path);
            in
            (baseName != "target") && (lib.cleanSourceFilter path type);
        };
        commonArgs = {
          pname = "rust-clorure";
          version = "0.1.0";
          inherit src;
          cargoLock.lockFile = ./Cargo.lock;
          CARGO_BUILD_JOBS = "2";
          RUST_TEST_THREADS = "2";
        };
      in
      {
        packages.default = pkgs.rustPlatform.buildRustPackage (commonArgs // {
          installPhase = ''
            runHook preInstall
            mkdir -p "$out/lib"
            find target -name 'librust_clorure*.rlib' -exec cp {} "$out/lib/" \;
            runHook postInstall
          '';
        });

        checks = {
          fmt = pkgs.runCommand "rust-clorure-fmt" {
            nativeBuildInputs = [ pkgs.cargo pkgs.rustc pkgs.rustfmt ];
          } ''
            cd ${src}
            cargo fmt --all --check
            touch "$out"
          '';

          clippy = pkgs.rustPlatform.buildRustPackage (commonArgs // {
            pname = "rust-clorure-clippy";
            nativeBuildInputs = [ pkgs.clippy ];
            buildPhase = ''
              runHook preBuild
              cargo clippy --offline --locked --all-targets -- -D warnings
              runHook postBuild
            '';
            doCheck = false;
            installPhase = ''
              mkdir -p "$out"
            '';
          });

          test = pkgs.rustPlatform.buildRustPackage (commonArgs // {
            pname = "rust-clorure-test";
            checkPhase = ''
              runHook preCheck
              cargo test --offline --locked -- --test-threads=2
              RUSTDOCFLAGS="-D warnings" cargo doc --offline --locked --no-deps
              runHook postCheck
            '';
            installPhase = ''
              mkdir -p "$out"
            '';
          });
        };

        devShells.default = pkgs.mkShell {
          packages =
            with pkgs;
            [
              cargo
              cargo-watch
              clippy
              pkg-config
              rust-analyzer
              rustc
              rustfmt
            ]
            ++ lib.optionals stdenv.hostPlatform.isLinux [
              mold
            ]
            ++ lib.optionals stdenv.hostPlatform.isDarwin [
              libiconv
            ];

          shellHook = ''
            export RUST_SRC_PATH="${pkgs.rustPlatform.rustLibSrc}"
            echo "Rust development shell ready"
          '';
        };
      });
}
