# The port's toolchain plus the Java oracle, so one container runs both sides of a comparison.
FROM rust:1
COPY --from=peersim-oracle /opt/java/openjdk /opt/java/openjdk
COPY --from=peersim-oracle /oracle /oracle
ENV PATH=/opt/java/openjdk/bin:$PATH CLASSPATH=/oracle/classes:/oracle/lib/*
