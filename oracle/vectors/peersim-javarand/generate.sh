#!/bin/sh
# Regenerates the peersim-javarand vectors with JDK 21 and the upstream PeerSim jar.
set -eu
cd "$(dirname "$0")/../.."
./prepare.sh
exec docker run --rm -v "$PWD":/oracle eclipse-temurin:21-jdk sh -c '
  javac -cp /oracle/vendor/peersim-1.0.5/peersim-1.0.5.jar -d /tmp/gen /oracle/vectors/peersim-javarand/GenVectors.java &&
  java -cp /tmp/gen:/oracle/vendor/peersim-1.0.5/peersim-1.0.5.jar GenVectors /oracle/vectors/peersim-javarand'
