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

mkdir -p printstream/{java,rust}
args=(/work/oracle/corpus/configs/cd_basic.txt simulation.cycles=2 network.size=8
    simulation.stdout=java.io.PrintStream)
(cd printstream/java && java -Dtrace.out=trace trace.Main "${args[@]}" >stdout)
(cd printstream/rust && /work/target/conformance/release/peersim --trace-out trace "${args[@]}" >stdout)
test -s printstream/java/simulation.stdout
test ! -s printstream/java/stdout
diff -ru printstream/java printstream/rust

mkdir -p full/{java,rust}
ln -s /dev/full full/java/simulation.stdout
ln -s /dev/full full/rust/simulation.stdout
(cd full/java && java peersim.Simulator "${args[@]}" >stdout)
(cd full/rust && /work/target/conformance/release/peersim "${args[@]}" >stdout)
diff -u full/java/stdout full/rust/stdout

java_status=0 rust_status=0
java peersim.Simulator "${args[@]}" simulation.stdout=peersim.config.NullPrintStream >java.stdout 2>java.stderr || java_status=$?
/work/target/conformance/release/peersim "${args[@]}" simulation.stdout=peersim.config.NullPrintStream >rust.stdout 2>rust.stderr || rust_status=$?
test "$java_status" -eq 1
test "$rust_status" -eq 1
diff -u java.stdout rust.stdout
for side in java rust; do
    grep -F 'Exception in thread "main" peersim.config.IllegalParameterException:' "$side.stderr" >"$side.error"
done
diff -u java.error rust.error
