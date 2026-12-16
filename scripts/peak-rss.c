/* peak-rss: run a command and record its peak RSS (ru_maxrss).
 *
 * Usage: peak-rss OUTPUT_FILE COMMAND [ARGS...]
 *
 * Forks, execs COMMAND, wait4()s for it, writes the child's ru_maxrss
 * (KiB on Linux, bytes on macOS) to OUTPUT_FILE, and exits with the
 * child's exit status. A tiny native helper is used because ru_maxrss
 * is a high-water mark inherited across fork: measuring from a large
 * parent process (e.g. Python with fixture data) would report the
 * parent's peak instead of the child's.
 */
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

int main(int argc, char **argv) {
    if (argc < 3) {
        return 126;
    }
    pid_t pid = fork();
    if (pid == 0) {
        execv(argv[2], &argv[2]);
        _exit(127);
    }
    if (pid < 0) {
        return 126;
    }
    int status;
    struct rusage usage;
    if (wait4(pid, &status, 0, &usage) < 0) {
        return 126;
    }
    FILE *out = fopen(argv[1], "w");
    if (out) {
        fprintf(out, "%ld\n", usage.ru_maxrss);
        fclose(out);
    }
    if (WIFEXITED(status)) {
        return WEXITSTATUS(status);
    }
    if (WIFSIGNALED(status)) {
        return 128 + WTERMSIG(status);
    }
    return 126;
}
