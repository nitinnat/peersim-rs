#!/bin/sh
# Regenerates data/*.txt from the vendored PeerSim jar on JDK 21. Run from anywhere; needs Docker.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
oracle=$(cd "$here/../.." && pwd)
docker run --rm -v "$oracle":/oracle eclipse-temurin:21-jdk sh -euc '
	cp=/oracle/vendor/peersim-1.0.5/peersim-1.0.5.jar
	v=/oracle/vectors/psgraph
	mkdir -p /tmp/cls "$v/data"
	javac -nowarn -Xlint:none -cp "$cp" -d /tmp/cls "$v"/GenVectors.java
	java -Xss64m --add-opens java.base/java.util=ALL-UNNAMED -cp "$cp:/tmp/cls" GenVectors "$v/data"
'
