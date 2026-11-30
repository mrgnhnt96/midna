// Local Network probe: a stand-in for midnad's Local Network use.
//
//   lnprobe <log> [--target IP:PORT] [--bonjour TYPE] [--late 1] [--exec PATH [--delay SECONDS]]
//
// Logs who it is (build tag, path, Mach-O UUID, pid), opens a Bonjour browse, and every 2 s
// tries a TCP connect to a LAN host (not the gateway: macOS lets that through) until it is
// allowed (or 15 min pass). Blocked = EHOSTUNREACH/EPERM at once. --late 1 opens the browse
// only once TCP is allowed (to see whether one answer covers both).
// With --exec it then execv()s PATH with the same arguments minus --exec, the way
// crates/midnad/src/upgrade.rs replaces a running midnad (same pid, new image). --delay waits
// that long first, so a new build can be put in place under the running one.
#include <arpa/inet.h>
#include <dns_sd.h>
#include <errno.h>
#include <fcntl.h>
#include <libproc.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <netinet/in.h>
#include <poll.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#ifndef BUILD
#define BUILD "unset"
#endif
static const char *build_tag = BUILD; // differs per build, so each build has its own UUID

static FILE *logf;
static double t0;

static double now(void) {
    struct timeval tv;
    gettimeofday(&tv, NULL);
    return tv.tv_sec + tv.tv_usec / 1e6;
}

static void say(const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    fprintf(logf, "[%s pid %d +%.1fs] ", build_tag, getpid(), now() - t0);
    vfprintf(logf, fmt, ap);
    fputc('\n', logf);
    fflush(logf);
    va_end(ap);
}

static void uuid_str(char out[37]) {
    const struct mach_header_64 *h = (const void *)_dyld_get_image_header(0);
    const struct load_command *lc = (const void *)(h + 1);
    for (uint32_t i = 0; i < h->ncmds; i++) {
        if (lc->cmd == LC_UUID) {
            const uint8_t *u = ((const struct uuid_command *)lc)->uuid;
            snprintf(out, 37, "%02X%02X%02X%02X-%02X%02X-%02X%02X-%02X%02X-%02X%02X%02X%02X%02X%02X",
                     u[0], u[1], u[2], u[3], u[4], u[5], u[6], u[7], u[8], u[9], u[10], u[11], u[12], u[13],
                     u[14], u[15]);
            return;
        }
        lc = (const void *)((const char *)lc + lc->cmdsize);
    }
    strcpy(out, "none");
}

// 1 allowed (connected or refused by the peer), 0 blocked by policy, -1 other (timeout...).
static int try_connect(const char *ip, int port, char *why, size_t n) {
    int s = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a = {.sin_family = AF_INET, .sin_port = htons(port)};
    inet_pton(AF_INET, ip, &a.sin_addr);
    fcntl(s, F_SETFL, O_NONBLOCK);
    int r = connect(s, (struct sockaddr *)&a, sizeof a), err = r == 0 ? 0 : errno;
    if (err == EINPROGRESS) {
        struct pollfd p = {.fd = s, .events = POLLOUT};
        if (poll(&p, 1, 2000) == 1) {
            socklen_t l = sizeof err;
            getsockopt(s, SOL_SOCKET, SO_ERROR, &err, &l);
        } else err = ETIMEDOUT;
    }
    close(s);
    snprintf(why, n, "%s", err ? strerror(err) : "connected");
    // A policy block fails at once; a timeout means the SYN went out, so access was allowed.
    if (err == 0 || err == ECONNREFUSED || err == ETIMEDOUT) return 1;
    if (err == EHOSTUNREACH || err == EPERM || err == ENETUNREACH) return 0;
    return -1;
}

static int browse_err = 1; // 1 = no answer yet
static void DNSSD_API on_browse(DNSServiceRef r, DNSServiceFlags f, uint32_t i, DNSServiceErrorType e,
                                const char *name, const char *type, const char *dom, void *ctx) {
    (void)r, (void)f, (void)i, (void)name, (void)type, (void)dom, (void)ctx;
    browse_err = e;
}

int main(int argc, char **argv) {
    t0 = now();
    if (argc < 2) {
        fprintf(stderr, "usage: lnprobe <log> [--target IP:PORT] [--bonjour TYPE] [--late 1] [--exec PATH]\n");
        return 2;
    }
    logf = fopen(argv[1], "a");
    if (!logf) return 3;
    char ip[64] = "192.168.0.2", *bonjour = "_midna-dev._tcp", *exec_path = NULL;
    int port = 9, delay = 0, late = 0;
    for (int i = 2; i + 1 < argc; i += 2) {
        if (!strcmp(argv[i], "--target")) sscanf(argv[i + 1], "%63[^:]:%d", ip, &port);
        else if (!strcmp(argv[i], "--bonjour")) bonjour = argv[i + 1];
        else if (!strcmp(argv[i], "--exec")) exec_path = argv[i + 1];
        else if (!strcmp(argv[i], "--delay")) delay = atoi(argv[i + 1]);
        else if (!strcmp(argv[i], "--late")) late = atoi(argv[i + 1]);
    }
    char path[PROC_PIDPATHINFO_MAXSIZE] = "?", uuid[37];
    proc_pidpath(getpid(), path, sizeof path);
    uuid_str(uuid);
    say("start: path=%s uuid=%s ppid=%d", path, uuid, getppid());

    // The browse stays open for the probe's whole life, like midnad's; its verdict is in the
    // system log (mDNSResponder "Local network access to bonjour ... policy"). The TCP connect
    // is retried until macOS lets it out, so the probe outlives any prompt it caused.
    DNSServiceRef browse = NULL;
    double ok_at = 0;
    if (!late) {
        DNSServiceErrorType be = DNSServiceBrowse(&browse, 0, 0, bonjour, NULL, on_browse, NULL);
        say("bonjour %s browse started (%d)", bonjour, be);
    }
    int attempts = 0, blocked = 0, tcp_ok = 0;
    double first_block = -1;
    char why[64];
    while (now() - t0 < 900 && !(tcp_ok && now() - t0 > 8 && now() - ok_at > (late ? 20 : 0))) {
        if (late && tcp_ok && !browse) {
            DNSServiceErrorType be = DNSServiceBrowse(&browse, 0, 0, bonjour, NULL, on_browse, NULL);
            say("bonjour %s browse started late (%d)", bonjour, be);
        }
        if (!tcp_ok) {
            attempts++;
            int r = try_connect(ip, port, why, sizeof why);
            if (r == 1) tcp_ok = 1, ok_at = now(), say("tcp %s:%d allowed (%s) on attempt %d", ip, port, why, attempts);
            else {
                if (r == 0 && first_block < 0) first_block = now() - t0;
                if (r == 0) blocked++;
                if (attempts <= 3 || attempts % 15 == 0) say("tcp %s:%d %s (%s)", ip, port, r == 0 ? "BLOCKED" : "error", why);
            }
        }
        double end = now() + 2;
        while (browse && now() < end) {
            struct pollfd p = {.fd = DNSServiceRefSockFD(browse), .events = POLLIN};
            if (poll(&p, 1, 200) == 1) {
                DNSServiceProcessResult(browse);
                if (browse_err != 1 && browse_err != 0) say("bonjour callback error %d", browse_err), browse_err = 1;
            }
        }
        if (!browse) sleep(2);
    }
    if (browse) DNSServiceRefDeallocate(browse);
    say("RESULT tcp=%s blocked_attempts=%d first_block=%.1fs attempts=%d", tcp_ok ? "ok" : "no", blocked,
        first_block, attempts);

    if (exec_path) {
        char *args[16];
        int k = 0;
        args[k++] = exec_path;
        for (int i = 1; i < argc && k < 15; i++) {
            if (!strcmp(argv[i], "--exec") || !strcmp(argv[i], "--delay")) { i++; continue; }
            args[k++] = argv[i];
        }
        args[k] = NULL;
        if (delay > 0) say("waiting %ds before execv", delay), sleep(delay);
        say("execv %s", exec_path);
        fclose(logf);
        execv(exec_path, args);
        logf = fopen(argv[1], "a");
        say("execv failed: %s", strerror(errno));
        return 1;
    }
    return 0;
}
