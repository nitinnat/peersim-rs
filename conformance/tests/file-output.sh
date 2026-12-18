#!/usr/bin/env bash
# Run in peersim-fuzz with the repository mounted at /work after conformance/run.sh.
set -euo pipefail
cd "$(mktemp -d)"
args=(/work/oracle/corpus/configs/cd_basic.txt simulation.cycles=2 network.size=8
    control.graph=GraphPrinter control.graph.protocol=lnk control.graph.outf=net
    control.values=ValueDumper control.values.protocol=avg control.values.outf=values)
for format in neighborlist edgelist chaco netmeter gml dot; do
    mkdir -p "$format"/{java,rust}
    cd "$format"
    (cd java && java peersim.Simulator "${args[@]}" control.graph.format="$format" >stdout)
    (cd rust && /work/target/conformance/release/peersim "${args[@]}" control.graph.format="$format" >stdout)
    test -s rust/net00000001.graph
    test -s rust/values00000001.vec
    diff -ru java rust
    cd ..
done
