#!/usr/bin/env bash
set -euo pipefail

rust=${1:-/work/target/conformance/release/peersim}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

cat >config <<'CONFIG'
random.seed 16
network.size 8
simulation.cycles 2
protocol.lnk IdleProtocol
protocol.co example.hot.InetCoordinates
init.i example.hot.InetInitializer
init.i.protocol co
init.w example.hot.WireInetTopology
init.w.protocol lnk
init.w.coord_protocol co
control.obs example.hot.InetObserver
control.obs.protocol lnk
control.obs.coord_protocol co
CONFIG

compare() {
    rm -rf java rust
    mkdir java rust
    local java_status=0 rust_status=0
    (cd java && java peersim.Simulator ../config "$@" >stdout 2>../java.stderr) || java_status=$?
    (cd rust && "$rust" ../config "$@" >stdout 2>../rust.stderr) || rust_status=$?
    test "$java_status" -eq "$rust_status"
    diff -ru java rust
}

compare
test -s rust/graph_dump00000000.dat
test -s rust/graph_dump00000001.dat
compare control.obs.undirected graphobserver.fast control.obs.file_base=topology
test -s rust/topology00000000.dat
compare network.size=0 include.init=w
test -f rust/graph_dump00000000.dat
test ! -s rust/graph_dump00000000.dat
compare control.obs.file_base=missing/topology
for stderr in java.stderr rust.stderr; do
    rg_pattern='java.io.FileNotFoundException: missing/topology00000000.dat (No such file or directory)'
    grep -Fq "$rg_pattern" "$stderr"
done
