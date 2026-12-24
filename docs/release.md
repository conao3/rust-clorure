# Releasing clorure

The crate is distributed through GitHub releases. `publish = false` in `Cargo.toml` prevents uploads to crates.io.

1. Set `version` in `Cargo.toml`, `Cargo.lock`, and `flake.nix`.
2. Add a `## <version>` section to `CHANGELOG.md`.
3. After CI passes on `master`, push the tag `v<version>`.

The tag runs the CI checks. The `release` job then checks that the tag matches `Cargo.toml` and creates a GitHub release from the matching changelog section. Preview the notes with:

```sh
./scripts/release-notes.sh v0.1.0
```
