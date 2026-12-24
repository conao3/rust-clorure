{
  description = "Rust development environment for rust-clorure";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, flake-utils, rust-overlay }:
    let
      supportedSystems = nixpkgs.lib.unique (
        flake-utils.lib.defaultSystems ++ [ "aarch64-linux" "x86_64-darwin" ]
      );
    in
    flake-utils.lib.eachSystem supportedSystems (system:
      let
        pkgs = import nixpkgs {
          inherit system;
          overlays = [ rust-overlay.overlays.default ];
        };
        lib = pkgs.lib;
        rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
        devToolchain = rustToolchain.override {
          extensions = [ "rust-analyzer" "rust-src" ];
        };
        rustPlatform = pkgs.makeRustPlatform {
          cargo = rustToolchain;
          rustc = rustToolchain;
        };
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
        packages.default = rustPlatform.buildRustPackage (commonArgs // {
          installPhase = ''
            runHook preInstall
            mkdir -p "$out/lib"
            find target -name 'libclorure*.rlib' -exec cp {} "$out/lib/" \;
            runHook postInstall
          '';
        });

        checks = {
          fmt = pkgs.runCommand "rust-clorure-fmt" {
            nativeBuildInputs = [ rustToolchain ];
          } ''
            cd ${src}
            cargo fmt --all --check
            touch "$out"
          '';

          clippy = rustPlatform.buildRustPackage (commonArgs // {
            pname = "rust-clorure-clippy";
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

          test = rustPlatform.buildRustPackage (commonArgs // {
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

          formal = pkgs.runCommand "clorure-formal" {
            nativeBuildInputs = [ pkgs.lean4 ];
          } ''
            for file in ${./formal}/*.lean; do
              lean "$file"
            done
            touch "$out"
          '';
        };

        devShells.default = pkgs.mkShell {
          packages =
            with pkgs;
            [
              cargo-watch
              devToolchain
              pkg-config
            ]
            ++ lib.optionals stdenv.hostPlatform.isLinux [
              mold
            ]
            ++ lib.optionals stdenv.hostPlatform.isDarwin [
              libiconv
            ];

          shellHook = ''
            export RUST_SRC_PATH="${devToolchain}/lib/rustlib/src/rust/library"
            echo "Rust development shell ready"
          '';
        };
      });
}
