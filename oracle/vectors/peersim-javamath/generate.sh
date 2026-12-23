#!/bin/sh
# Regenerates the peersim-javamath vectors with JDK 21 on arm64, then reruns the generator under the
# interpreter, C1 only, C2 only and -Xcomp and fails if any mode gives different output.
cd "$(dirname "$0")/../.." && exec docker run --rm --platform linux/arm64 -v "$PWD":/oracle eclipse-temurin:21-jdk sh -c '
  set -e
  javac -d /tmp/gen /oracle/vectors/peersim-javamath/GenVectors.java
  java -cp /tmp/gen GenVectors /oracle/vectors/peersim-javamath
  i=0
  for mode in -Xint -XX:TieredStopAtLevel=1 -XX:-TieredCompilation -Xcomp; do
    i=$((i + 1)); mkdir -p /tmp/mode$i
    (java $mode -cp /tmp/gen GenVectors /tmp/mode$i && cmp /oracle/vectors/peersim-javamath/math.txt /tmp/mode$i/math.txt && echo "$mode: identical") &
  done
  wait
  [ "$(ls /tmp/mode*/math.txt | wc -l)" = 4 ]'
