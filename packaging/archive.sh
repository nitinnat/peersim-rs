#!/usr/bin/env bash
# Builds the commands and packs them with all license notices into dist/, for example
#   packaging/archive.sh linux-x86_64
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/peersim-cli/Cargo.toml)
name=peersim-rs-v$version-$1
out=dist/$name
rm -rf "$out"
mkdir -p "$out/licenses"

packages=(-p peersim-cli -p peersim-range -p peersim-trace)
CARGO_PROFILE_RELEASE_STRIP=symbols cargo build --locked --release "${packages[@]}"
cp "${CARGO_TARGET_DIR:-target}"/release/{peersim,peersim-plot,rangesim,checkconfig,tracediff} "$out"
cp README.md LICENSE "$out"

cp crates/peersim-javamath/NOTICE "$out/licenses/fdlibm-NOTICE"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$out/licenses/rust-std.html"
cargo tree --locked "${packages[@]}" --edges normal --prefix none --format '{p}' |
	awk 'NF && !/\(\// && !seen[$1 $2]++ { print $1 "-" substr($2, 2) }' |
	while read -r crate; do
		mkdir "$out/licenses/$crate"
		cp "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"$crate"/LICENSE* "$out/licenses/$crate"
	done

if tar --version | grep -q GNU; then owner=(--owner=0 --group=0); else owner=(--uid 0 --gid 0); fi
COPYFILE_DISABLE=1 tar -C dist "${owner[@]}" -czf "dist/$name.tar.gz" "$name"
echo "dist/$name.tar.gz"
