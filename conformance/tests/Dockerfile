# The port's container plus the Java oracle, so the stand-in binary in fake/ can run both.
FROM rust:1
COPY --from=peersim-oracle /opt/java/openjdk /opt/java/openjdk
COPY --from=peersim-oracle /oracle /oracle
ENV PATH=/opt/java/openjdk/bin:$PATH CLASSPATH=/oracle/classes:/oracle/lib/*
