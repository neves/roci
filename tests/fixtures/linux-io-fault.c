#define _GNU_SOURCE
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <unistd.h>

__attribute__((constructor))
static void disable_key_entropy(void) {
    if (getenv("ROCI_TEST_DENY_KEY_ENTROPY") == NULL)
        return;
    struct sock_filter instructions[] = {
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
        BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getrandom, 0, 3),
        BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, args[1])),
        BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 32, 0, 1),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EIO),
        BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
    };
    struct sock_fprog filter = {
        .len = sizeof(instructions) / sizeof(*instructions),
        .filter = instructions,
    };
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 ||
        prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &filter, 0, 0) != 0)
        abort();
}

static int matches_path(const char *path, const char *variable) {
    const char *prefix = getenv(variable);
    return prefix != NULL && strncmp(path, prefix, strlen(prefix)) == 0;
}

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
            const char *collision = getenv("ROCI_TEST_CREATE_DIRECTORY_BEFORE_WRITE");
            if (collision == NULL) {
                errno = EIO;
                return -1;
            }
            if (mkdir(collision, 0700) != 0)
                abort();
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
    if (((flags & AT_EMPTY_PATH) && path[0] == '\0' &&
         matches_fd(fd, "ROCI_TEST_FSTAT_PATH_PREFIX")) ||
        (!(flags & AT_SYMLINK_NOFOLLOW) && matches_path(path, "ROCI_TEST_STAT_PATH_PREFIX")) ||
        ((flags & AT_SYMLINK_NOFOLLOW) && strcmp(path, "unknown-entry") == 0 &&
         matches_fd(fd, "ROCI_TEST_UNTYPED_DIRECTORY_PREFIX"))) {
        errno = EIO;
        return -1;
    }
    int (*real_statx)(int, const char *, int, unsigned int, struct statx *) =
        dlsym(RTLD_NEXT, "statx");
    return real_statx(fd, path, flags, mask, result);
}

int fstatat64(int fd, const char *path, struct stat64 *result, int flags) {
    if ((flags & AT_SYMLINK_NOFOLLOW) && strcmp(path, "unknown-entry") == 0 &&
        matches_fd(fd, "ROCI_TEST_UNTYPED_DIRECTORY_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_fstatat64)(int, const char *, struct stat64 *, int) =
        dlsym(RTLD_NEXT, "fstatat64");
    return real_fstatat64(fd, path, result, flags);
}

int open64(const char *path, int flags, ...) {
    if (((flags & O_CREAT) && matches_path(path, "ROCI_TEST_CREATE_PATH_PREFIX")) ||
        ((flags & O_ACCMODE) == O_RDONLY && matches_path(path, "ROCI_TEST_READ_PATH_PREFIX"))) {
        errno = EIO;
        return -1;
    }
    int (*real_open64)(const char *, int, ...) = dlsym(RTLD_NEXT, "open64");
    if ((flags & O_CREAT) || (flags & O_TMPFILE) == O_TMPFILE) {
        va_list args;
        va_start(args, flags);
        mode_t mode = va_arg(args, mode_t);
        va_end(args);
        return real_open64(path, flags, mode);
    }
    return real_open64(path, flags);
}

int futimens(int fd, const struct timespec times[2]) {
    if (matches_fd(fd, "ROCI_TEST_FUTIMENS_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_futimens)(int, const struct timespec *) = dlsym(RTLD_NEXT, "futimens");
    return real_futimens(fd, times);
}

struct dirent64 *readdir64(DIR *directory) {
    int saved_errno = errno;
    if (matches_fd(dirfd(directory), "ROCI_TEST_READDIR_PATH_PREFIX")) {
        errno = EIO;
        return NULL;
    }
    int untyped = matches_fd(dirfd(directory), "ROCI_TEST_UNTYPED_DIRECTORY_PREFIX");
    struct dirent64 *(*real_readdir64)(DIR *) = dlsym(RTLD_NEXT, "readdir64");
    errno = saved_errno;
    struct dirent64 *entry = real_readdir64(directory);
    if (untyped && entry != NULL && strcmp(entry->d_name, "unknown-entry") == 0)
        entry->d_type = DT_UNKNOWN;
    return entry;
}

int mkdir(const char *path, mode_t mode) {
    if (matches_path(path, "ROCI_TEST_MKDIR_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_mkdir)(const char *, mode_t) = dlsym(RTLD_NEXT, "mkdir");
    int result = real_mkdir(path, mode);
    if (result == 0 && matches_path(path, "ROCI_TEST_REPLACE_CREATED_DIRECTORY")) {
        if (rmdir(path) != 0)
            abort();
        int file = open(path, O_WRONLY | O_CREAT | O_EXCL, 0600);
        if (file < 0 || close(file) != 0)
            abort();
    }
    return result;
}

int symlink(const char *source, const char *destination) {
    if (matches_path(source, "ROCI_TEST_SYMLINK_SOURCE_PREFIX")) {
        errno = EIO;
        return -1;
    }
    int (*real_symlink)(const char *, const char *) = dlsym(RTLD_NEXT, "symlink");
    return real_symlink(source, destination);
}

char *realpath(const char *path, char *result) {
    const char *missing = getenv("ROCI_TEST_MISSING_REALPATH");
    const char *broken = getenv("ROCI_TEST_BROKEN_REALPATH");
    if (missing != NULL && strcmp(path, missing) == 0) {
        errno = ENOENT;
        return NULL;
    }
    if (broken != NULL && strcmp(path, broken) == 0) {
        errno = EIO;
        return NULL;
    }
    char *(*real_realpath)(const char *, char *) = dlsym(RTLD_NEXT, "realpath");
    return real_realpath(path, result);
}

char *getcwd(char *buffer, size_t size) {
    if (getenv("ROCI_TEST_FAIL_GETCWD") != NULL) {
        errno = ENOENT;
        return NULL;
    }
    char *(*real_getcwd)(char *, size_t) = dlsym(RTLD_NEXT, "getcwd");
    return real_getcwd(buffer, size);
}

ssize_t pread64(int fd, void *buffer, size_t length, off64_t offset) {
    if (matches_fd(fd, "ROCI_TEST_PREAD_PATH_PREFIX")) {
        errno = EIO;
        return -1;
    }
    ssize_t (*real_pread64)(int, void *, size_t, off64_t) = dlsym(RTLD_NEXT, "pread64");
    return real_pread64(fd, buffer, length, offset);
}
