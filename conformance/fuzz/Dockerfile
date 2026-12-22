# The port's toolchain plus the Java oracle, so one container runs both sides of a comparison.
FROM rust:1
COPY --from=peersim-oracle /opt/java/openjdk /opt/java/openjdk
COPY --from=peersim-oracle /oracle /oracle
ENV PATH=/opt/java/openjdk/bin:$PATH CLASSPATH=/oracle/classes:/oracle/lib/peersim-1.0.5.jar:/oracle/lib/djep-1.0.0.jar:/oracle/lib/jep-2.3.0.jar
# Comparisons with Java need the defects that are fixed by default.
ENV PEERSIM_COMPAT=1.0.5
