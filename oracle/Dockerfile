FROM eclipse-temurin:21-jdk
WORKDIR /oracle
COPY vendor/peersim-1.0.5/*.jar lib/
COPY src/trace src/trace
RUN javac -Xlint:all -Werror -cp 'lib/*' -d classes src/trace/*.java
ENV CLASSPATH=/oracle/classes:/oracle/lib/peersim-1.0.5.jar:/oracle/lib/djep-1.0.0.jar:/oracle/lib/jep-2.3.0.jar
