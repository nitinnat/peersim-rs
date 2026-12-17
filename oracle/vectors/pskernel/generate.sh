#!/bin/sh
# Regenerates data/*.txt from the vendored PeerSim jar on JDK 21. Run from anywhere; needs Docker.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
oracle=$(cd "$here/../.." && pwd)
docker run --rm -e BENCH -v "$oracle":/oracle eclipse-temurin:21-jdk sh -euc '
	cp=/oracle/vendor/peersim-1.0.5/peersim-1.0.5.jar:/oracle/vendor/peersim-1.0.5/jep-2.3.0.jar:/oracle/vendor/peersim-1.0.5/djep-1.0.0.jar
	v=/oracle/vectors/pskernel
	mkdir -p /tmp/cls "$v/data"
	javac -nowarn -cp "$cp" -d /tmp/cls "$v"/src/*.java
	for main in HeapGen SchedGen TimeGen PermGen StatsGen PowGen MiscGen ${BENCH:+HeapBench}; do
		java -cp "$cp:/tmp/cls" "$main" "$v/data"
	done
'
