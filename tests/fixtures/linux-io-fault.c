#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int matches_fd(int fd, const char *variable) {
    const char *prefix = getenv(variable);
    if (prefix == NULL)
        return 0;
    char link[64];
    char path[4096];
    snprintf(link, sizeof(link), "/proc/self/fd/%d", fd);
    ssize_t length = readlink(link, path, sizeof(path) - 1);
    if (length < 0)
        return 0;
    path[length] = '\0';
    return strncmp(path, prefix, strlen(prefix)) == 0;
}

ssize_t write(int fd, const void *buffer, size_t length) {
    if (matches_fd(fd, "ROCI_TEST_WRITE_PATH_PREFIX")) {
        static _Atomic unsigned long calls;
        const char *when = getenv("ROCI_TEST_WRITE_FAILURE_CALL");
        unsigned long occurrence = when == NULL ? 1 : strtoul(when, NULL, 10);
        if (atomic_fetch_add(&calls, 1) + 1 == occurrence) {
            errno = EIO;
            return -1;
        }
    }
    ssize_t (*real_write)(int, const void *, size_t) = dlsym(RTLD_NEXT, "write");
    return real_write(fd, buffer, length);
}

int fchmod(int fd, mode_t mode) {
    if (matches_fd(fd, "ROCI_TEST_FCHMOD_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_fchmod)(int, mode_t) = dlsym(RTLD_NEXT, "fchmod");
    return real_fchmod(fd, mode);
}

int fstat64(int fd, struct stat64 *result) {
    if (matches_fd(fd, "ROCI_TEST_FSTAT_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_fstat64)(int, struct stat64 *) = dlsym(RTLD_NEXT, "fstat64");
    return real_fstat64(fd, result);
}

int statx(int fd, const char *path, int flags, unsigned int mask, struct statx *result) {
    if ((flags & AT_EMPTY_PATH) && path[0] == '\0' &&
        matches_fd(fd, "ROCI_TEST_FSTAT_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_statx)(int, const char *, int, unsigned int, struct statx *) =
        dlsym(RTLD_NEXT, "statx");
    return real_statx(fd, path, flags, mask, result);
}
