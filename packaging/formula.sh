#!/usr/bin/env bash
# Prints the Homebrew formula for the archives of a release, given its SHA256SUMS:
#   packaging/formula.sh SHA256SUMS >Formula/peersim.rb
set -euo pipefail
sums=$1
formula=$(dirname "$0")/../Formula/peersim.rb
version=$(sed -n 's/.*peersim-rs-v\(.*\)-linux-x86_64\.tar\.gz$/\1/p' "$sums")
for platform in {macos,linux}-{aarch64,x86_64}; do
	grep -q "^[0-9a-f]\{64\}  peersim-rs-v$version-$platform\.tar\.gz$" "$sums" ||
		{ echo "$sums has no archive for $platform" >&2; exit 1; }
done

archive() { # <platform>
	local file=peersim-rs-v$version-$1.tar.gz
	echo "      url \"https://github.com/nitinnat/peersim-rs/releases/download/v$version/$file\""
	echo "      sha256 \"$(awk -v file="$file" '$2 == file { print $1 }' "$sums")\""
}

cat <<EOF
class Peersim < Formula
  desc "Peer-to-peer network simulator that runs PeerSim configurations"
  homepage "https://github.com/nitinnat/peersim-rs"
  version "$version"
  license "GPL-2.0-only"

  on_macos do
    on_arm do
$(archive macos-aarch64)
    end
    on_intel do
$(archive macos-x86_64)
    end
  end

  on_linux do
    on_arm do
$(archive linux-aarch64)
    end
    on_intel do
$(archive linux-x86_64)
    end
  end

  def install
    bin.install "peersim", "peersim-plot", "rangesim", "checkconfig", "tracediff"
    pkgshare.install "licenses"
  end

$(sed -n '/^  test do/,$p' "$formula")
EOF
