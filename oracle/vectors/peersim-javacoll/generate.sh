#!/bin/sh
# Regenerates the javacoll vectors with JDK 21.
cd "$(dirname "$0")/../.." && exec docker run --rm --platform linux/arm64 -v "$PWD":/oracle eclipse-temurin:21-jdk sh -c '
  javac -d /tmp/gen /oracle/vectors/javacoll/GenVectors.java &&
  java -cp /tmp/gen GenVectors /oracle/vectors/javacoll'
