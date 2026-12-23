#!/bin/sh
# Regenerates expected/*.out from cases/*.case with the real PeerSim 1.0.5 classes.
# Run from the project root:
#   oracle/prepare.sh
#   docker run --rm -v "$PWD":/work -w /work/oracle/vectors/peersim-config eclipse-temurin:21-jdk sh run.sh
#
# Case file: tab-separated lines, fields escaped with \\ \t \n \r \uXXXX.
#   arg <string>            one ParsedProperties command-line argument (file paths are relative to this directory)
#   registry <class name>   class known to the Rust-side registry (ignored here: Java uses the real classpath)
#   symbols <expr>          symbol table of a bare GroupJep parse, in enumeration order
#   <query> <name> [<default>]   contains, int, long, double, bool, string, names, pid, lookup, lookup_i, class,
#                                and the _d forms taking a default
#   dumpall                 every key read as string/int/long/double/bool, and getNames of every prefix
#   fast                    FastConfig linkable and transport tables
# Output: the query line, "=>", then "ok <value>" (doubles as IEEE bits, NaN canonical) or "ex <class> <short message>".
set -e
V=../../vendor/peersim-1.0.5
BUILD=/tmp/peersim-config-build
CP=$V/peersim-1.0.5.jar:$V/jep-2.3.0.jar:$V/djep-1.0.0.jar
mkdir -p $BUILD/main $BUILD/a $BUILD/b $BUILD/dup expected
javac -nowarn -cp $CP -d $BUILD/main Driver.java GenExpr.java GenFuzz.java
javac -nowarn -d $BUILD/a dupa/Dup.java
javac -nowarn -d $BUILD/b dupb/Dup.java
javac -nowarn -d $BUILD/dup twice/Twice.java
java -cp $BUILD/main GenExpr > inputs/generated_expr.txt
java -cp $BUILD/main GenFuzz
for c in cases/*.case; do
	n=$(basename $c .case)
	java -cp $CP:$BUILD/main:$BUILD/a:$BUILD/b:$BUILD/dup:$BUILD/dup Driver $c > expected/$n.out || true
done
wc -l expected/*.out | tail -1
