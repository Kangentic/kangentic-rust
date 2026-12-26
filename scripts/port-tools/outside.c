/*
 * Loaded before a program's own libraries (LD_PRELOAD) in the test container, for scripts/port-tools/checks. It writes
 * down each address the program and all that it starts ask for, and moves their clock. A proxy would miss whatever does
 * not ask for one, and the clock of the container is that of the computer, which only root can set.
 *
 *   PORT_TOOLS_ADDRESSES  a file. Each line: the program, `name` or `connect`, the address, the port
 *   PORT_TOOLS_CLOCK      a file of 8 bytes: the seconds to add to the time of day, read each time
 */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <netinet/in.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

static void note(const char *what, const char *address, const char *port) {
  int before = errno;
  const char *file = getenv("PORT_TOOLS_ADDRESSES");
  char line[512];
  int length = snprintf(line, sizeof line, "%s %s %s %s\n", program_invocation_short_name, what, address, port);
  int out = file ? open(file, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC, 0600) : -1;
  if (out >= 0) {
    if (length > 0 && length < (int)sizeof line && write(out, line, (size_t)length) < 0) { /* nothing to be done */ }
    close(out);
  }
  errno = before;
}

int getaddrinfo(const char *node, const char *service, const struct addrinfo *hints, struct addrinfo **found) {
  static int (*real)(const char *, const char *, const struct addrinfo *, struct addrinfo **);
  if (!real) *(void **)&real = dlsym(RTLD_NEXT, "getaddrinfo");
  if (node) note("name", node, service ? service : "-");
  return real(node, service, hints, found);
}

int connect(int socket, const struct sockaddr *address, socklen_t length) {
  static int (*real)(int, const struct sockaddr *, socklen_t);
  if (!real) *(void **)&real = dlsym(RTLD_NEXT, "connect");
  char text[INET6_ADDRSTRLEN] = "", port[8];
  if (address && address->sa_family == AF_INET && length >= sizeof(struct sockaddr_in)) {
    const struct sockaddr_in *four = (const struct sockaddr_in *)address;
    inet_ntop(AF_INET, &four->sin_addr, text, sizeof text);
    snprintf(port, sizeof port, "%u", ntohs(four->sin_port));
    note("connect", text, port);
  } else if (address && address->sa_family == AF_INET6 && length >= sizeof(struct sockaddr_in6)) {
    const struct sockaddr_in6 *six = (const struct sockaddr_in6 *)address;
    inet_ntop(AF_INET6, &six->sin6_addr, text, sizeof text);
    snprintf(port, sizeof port, "%u", ntohs(six->sin6_port));
    note("connect", text, port);
  }
  return real(socket, address, length);
}

static int64_t moved(void) {
  static volatile const int64_t *seconds;
  static int asked;
  if (!asked) {
    const char *file = getenv("PORT_TOOLS_CLOCK");
    int in = file ? open(file, O_RDONLY | O_CLOEXEC) : -1;
    if (in >= 0) {
      void *map = mmap(NULL, sizeof *seconds, PROT_READ, MAP_SHARED, in, 0);
      if (map != MAP_FAILED) seconds = map;
      close(in);
    }
    asked = 1;
  }
  return seconds ? *seconds : 0;
}

int clock_gettime(clockid_t clock, struct timespec *now) {
  static int (*real)(clockid_t, struct timespec *);
  if (!real) *(void **)&real = dlsym(RTLD_NEXT, "clock_gettime");
  int status = real(clock, now);
  if (status == 0 && (clock == CLOCK_REALTIME || clock == CLOCK_REALTIME_COARSE)) now->tv_sec += moved();
  return status;
}

int gettimeofday(struct timeval *restrict now, void *restrict zone) {
  static int (*real)(struct timeval *, void *);
  if (!real) *(void **)&real = dlsym(RTLD_NEXT, "gettimeofday");
  int status = real(now, zone);
  if (status == 0 && now) now->tv_sec += moved();
  return status;
}

time_t time(time_t *given) {
  struct timespec now;
  clock_gettime(CLOCK_REALTIME, &now);
  if (given) *given = now.tv_sec;
  return now.tv_sec;
}
