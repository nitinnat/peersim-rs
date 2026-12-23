// launch REPORT COMMAND...: runs a command and writes its seconds and peak memory in KiB to REPORT.
// Linux counts the memory of the process that starts a command as the command's own, and Python's is more than small runs need.
#define _GNU_SOURCE
#include <spawn.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <time.h>

extern char **environ;

int main(int argc, char **argv) {
    struct timespec start, end;
    struct rusage usage;
    pid_t pid;
    int status;
    if (argc < 3) return 2;
    clock_gettime(CLOCK_MONOTONIC, &start);
    if (posix_spawnp(&pid, argv[2], NULL, NULL, argv + 2, environ)) return 127;
    if (wait4(pid, &status, 0, &usage) != pid) return 126;
    clock_gettime(CLOCK_MONOTONIC, &end);
    FILE *report = fopen(argv[1], "w");
    if (!report) return 126;
    fprintf(report, "%.9f %ld\n", end.tv_sec - start.tv_sec + (end.tv_nsec - start.tv_nsec) / 1e9, usage.ru_maxrss);
    if (fclose(report)) return 126;
    return WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
}
