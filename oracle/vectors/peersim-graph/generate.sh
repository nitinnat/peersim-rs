#!/bin/sh
# Regenerates data/*.txt from the upstream PeerSim jar on JDK 21.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
oracle=$(cd "$here/../.." && pwd)
"$oracle/prepare.sh"
docker run --rm -v "$oracle":/oracle eclipse-temurin:21-jdk sh -euc '
	cp=/oracle/vendor/peersim-1.0.5/peersim-1.0.5.jar
	v=/oracle/vectors/peersim-graph
	mkdir -p /tmp/cls "$v/data"
	javac -nowarn -Xlint:none -cp "$cp" -d /tmp/cls "$v"/GenVectors.java
	java -Xss64m --add-opens java.base/java.util=ALL-UNNAMED -cp "$cp:/tmp/cls" GenVectors "$v/data"
'
