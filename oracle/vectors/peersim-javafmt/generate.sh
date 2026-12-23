#!/bin/sh
# Regenerates the peersim-javafmt vectors with JDK 21. Pass "bulk" to also regenerate
# double_bulk.txt (500 million doubles) and float_exhaustive.txt (every float).
cd "$(dirname "$0")/../.." && exec docker run --rm -v "$PWD":/oracle eclipse-temurin:21-jdk sh -c '
  javac -encoding UTF-8 -d /tmp/gen /oracle/vectors/peersim-javafmt/GenVectors.java &&
  java -cp /tmp/gen GenVectors /oracle/vectors/peersim-javafmt '"$1"
