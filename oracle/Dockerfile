FROM eclipse-temurin:21-jdk
WORKDIR /oracle
COPY vendor/peersim-1.0.5/*.jar lib/
COPY src/trace src/trace
RUN javac -Xlint:all -Werror -cp 'lib/*' -d classes src/trace/*.java
# On x86-64, Math.exp, log and pow use Intel's routines unless this flag selects fdlibm, as on
# ARM64. Options from an environment variable would print a note to stderr.
RUN if [ "$(uname -m)" = x86_64 ]; then \
        cd "$JAVA_HOME/bin" && mv java java-unpinned && \
        printf '#!/bin/sh\nexec "${0%%/*}/java-unpinned" -XX:+UnlockDiagnosticVMOptions -XX:-UseLibmIntrinsic "$@"\n' >java && \
        chmod +x java; \
    fi
ENV CLASSPATH=/oracle/classes:/oracle/lib/peersim-1.0.5.jar:/oracle/lib/djep-1.0.0.jar:/oracle/lib/jep-2.3.0.jar
