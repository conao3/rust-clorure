#!/usr/bin/env bash
# Prints the CHANGELOG.md section for a release tag after checking it against Cargo.toml.
set -euo pipefail

tag=${1:?usage: release-notes.sh v<version>}
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
if [ "$tag" != "v$version" ]; then
	echo "tag '$tag' does not match the Cargo.toml version '$version'" >&2
	exit 1
fi

notes=$(awk -v heading="## $version" '
	/^## / { inside = ($0 == heading); next }
	inside { print }
' CHANGELOG.md)
if [ -z "${notes//[[:space:]]/}" ]; then
	echo "CHANGELOG.md has no notes under '## $version'" >&2
	exit 1
fi
printf '%s\n' "$notes"
