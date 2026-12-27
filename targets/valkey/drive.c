/*
 * Drives a Valkey server from inside its own process: its wait for events is here (the linker's --wrap=epoll_wait).
 * When the server has nothing left to do, the next command goes to one of its clients, the other ends of unix sockets
 * in this process; when an input's commands are all done, the harness is asked for the next input. So every command
 * goes through the server's own reading, parsing, running and answering, DONE means that the server is at rest, and no
 * network and no second process is in it.
 *
 * First the lines of the file `state` are sent: the state every input starts from.
 *
 * The grammar:
 * 1. An input is commands one after the other. What an input is short of reads as zeroes.
 * 2. A command is a byte that picks the client (its low 2 bits), two bytes that pick the command, then its arguments.
 * 3. The commands are the server's own table without those for administrators, scripts and clusters (`allowed`).
 * 4. The arguments are what that table says the command takes: a byte says how often one that may repeat comes, whether
 *    an optional one does (one value in four), and which of several.
 * 5. A key is picked by a byte, three in four times among the keys that hold what the command is for.
 * 6. Numbers, names, stream IDs and patterns are picked by a byte from short lists; a string's byte from 0xe0 on gives
 *    the string itself instead: a byte for its length, then its bytes.
 * 7. A count of what follows ("numkeys") is right, but for one byte value in sixteen.
 * 8. RESTORE's payload is what DUMP gives of one of the keys with up to 3 bytes changed, and a right checksum.
 * 9. With the first byte from 0xfc on the client is sent plain bytes instead: a byte for how many, then they.
 * 10. Time stands still for the server. With 0xf8 to 0xfb as the first byte it goes on by a time picked by
 *    the next byte, up to an hour, and the server does what is then due (keys expire, waits end).
 * 11. `calls` and `accepted` of the block count the commands and those that were not answered with an error.
 */
#include "server.h"
#include "bio.h"
#include "crc64.h"
#include "rdb.h"

#include <sched.h>
#include <sys/epoll.h>
#include <sys/socket.h>
#include <sys/un.h>

/* The map is of the server's edges, not of these. */
#pragma clang attribute push(__attribute__((no_sanitize("coverage"))), apply_to = function)

/* The harness (harness/src/bin/valkey.rs). */
extern const unsigned char *harness_next(size_t *size);
extern void harness_called(bool accepted);
extern void harness_found(const char *report);

int __real_gettimeofday(struct timeval *time, void *zone);
time_t __real_time(time_t *time);
int __real_epoll_wait(int fd, struct epoll_event *events, int most, int timeout);
void createDumpPayload(rio *payload, robj *o, robj *key, int dbid);
void __asan_set_error_report_callback(void (*callback)(const char *));

/* A report ends in SIGABRT, which the harness takes; the signals are the harness's own. */
const char *__asan_default_options(void) {
    return "abort_on_error=1:detect_leaks=0:symbolize=0:handle_segv=0:handle_sigbus=0:handle_sigfpe=0:handle_sigill=0:"
           "handle_abort=0:allocator_may_return_null=1:quarantine_size_mb=8:malloc_context_size=6";
}

#define SOCKET "socket"
#define CLIENTS 4
#define MOST_ARGUMENTS 64
#define COUNT(list) (sizeof(list) / sizeof((list)[0]))

static int clients[CLIENTS] = {-1, -1, -1, -1};

static const unsigned char *input;
static size_t left;

static unsigned byte(void) {
    if (!left) return 0;
    left--;
    return *input++;
}

/* ---- The other ends ---- */

static void say(int client, const char *bytes, size_t size) {
    for (int again = 0; again < 2; again++) {
        if (clients[client] >= 0 && send(clients[client], bytes, size, MSG_NOSIGNAL | MSG_DONTWAIT) >= 0) return;
        /* The server closed it, as QUIT asks for: a new one. */
        if (clients[client] >= 0) {
            if (errno == EAGAIN) return;
            close(clients[client]);
        }
        struct sockaddr_un address = {.sun_family = AF_UNIX, .sun_path = SOCKET};
        clients[client] = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (connect(clients[client], (struct sockaddr *)&address, sizeof(address))) {
            perror("drive: connect");
            exit(1);
        }
        send(clients[client], "AUTH rewind\r\n", 13, MSG_NOSIGNAL | MSG_DONTWAIT);
    }
}

/* Reads what the server answered, so that it never waits for that. */
static int heard(void) {
    static char answer[64 << 10];
    int any = 0;
    for (int client = 0; client < CLIENTS; client++)
        while (clients[client] >= 0 && recv(clients[client], answer, sizeof(answer), MSG_DONTWAIT) > 0) any = 1;
    return any;
}

/* ---- What a command is made of ---- */

static struct {
    const struct serverCommand *container, *command;
} *commands;
static int commands_count;

static const struct {
    const char *name;
    serverCommandGroup group;
} keys[] = {
    {"text", COMMAND_GROUP_STRING},      {"number", COMMAND_GROUP_STRING},   {"long", COMMAND_GROUP_STRING},
    {"bits", COMMAND_GROUP_BITMAP},      {"list", COMMAND_GROUP_LIST},       {"list-long", COMMAND_GROUP_LIST},
    {"set-ints", COMMAND_GROUP_SET},     {"set", COMMAND_GROUP_SET},         {"set-long", COMMAND_GROUP_SET},
    {"zset", COMMAND_GROUP_SORTED_SET},  {"zset-long", COMMAND_GROUP_SORTED_SET}, {"geo", COMMAND_GROUP_GEO},
    {"hash", COMMAND_GROUP_HASH},        {"hash-long", COMMAND_GROUP_HASH},  {"hash-expiring", COMMAND_GROUP_HASH},
    {"stream", COMMAND_GROUP_STREAM},    {"stream-long", COMMAND_GROUP_STREAM}, {"hll", COMMAND_GROUP_HYPERLOGLOG},
    {"hll-dense", COMMAND_GROUP_HYPERLOGLOG}, {"none", COMMAND_GROUP_GENERIC},
};
static sds dumps[COUNT(keys)];

/* No large negative count: SRANDMEMBER and its like answer with as many members, as they should. */
static const char *integers[] = {"0", "1", "2", "3", "5", "7", "16", "100", "1000", "-1", "-2", "-3", "-100", "65535",
                                 "65536", "2147483647", "2147483648", "4294967296", "9223372036854775806",
                                 "9223372036854775807", "-9223372036854775808"};
static const char *doubles[] = {"0", "1", "-1", "1.5", "3", "100", "inf", "-inf", "nan", "1e308", "-0", "0.000001"};
static const char *times[] = {"0", "1", "-1", "4102444800", "4102444800000", "9223372036854775807"};
static const char *strings[] = {"a", "b", "c", "d", "e", "f", "g", "h", "1", "2", "3", "10", "-1", "3.5", "", "Palermo",
                                "Catania", "12345678901234567890", "\xff\x00",
                                "a string that is longer than what a listpack or an embedded string takes, 64 bytes"};
static const char *patterns[] = {"*", "s*", "[a-", "?", "*l*o*n*g*", "hash-*", "\\", "[^a]*"};
static const char *ids[] = {"1-1", "2-1", "3-1", "5-1", "9-9", "0", "0-0", "$", ">", "-", "+", "*", "7-*", "(2-1",
                            "18446744073709551615-18446744073709551615", "18446744073709551615"};
static const char *ends[] = {"-inf", "+inf", "(1", "(a", "[a", "[c", "-", "+", "0", "5", "(0"};
#define PICK(list) (list)[byte() % COUNT(list)]

static sds arguments[MOST_ARGUMENTS];
static int arguments_count;
/* Where the count of what follows is, or -1; and how many followed. */
static int number, followed;

static void add(sds argument) {
    if (arguments_count == MOST_ARGUMENTS) {
        sdsfree(argument);
        return;
    }
    arguments[arguments_count++] = argument;
}

static sds payload(void) {
    sds dump = dumps[byte() % COUNT(dumps)];
    dump = dump ? sdsdup(dump) : sdsnew("\0");
    size_t size = sdslen(dump);
    for (int changes = byte() % 4; changes > 0 && size; changes--) {
        size_t at = (byte() | byte() << 8) % size;
        dump[at] = (char)byte();
    }
    unsigned char version[2] = {RDB_VERSION & 0xff, RDB_VERSION >> 8};
    dump = sdscatlen(dump, version, 2);
    uint64_t sum = crc64(0, (unsigned char *)dump, sdslen(dump));
    return sdscatlen(dump, &sum, 8);
}

static sds string(const char *name, serverCommandGroup group) {
    if (!strcmp(name, "serialized-value")) return payload();
    if (!strcmp(name, "group")) return sdsnew(byte() % 4 ? "group" : "group2");
    if (strstr(name, "consumer")) return sdscatprintf(sdsempty(), "consumer%d", byte() % 3);
    unsigned first = byte();
    if (first >= 0xe0) {
        size_t size = byte();
        if (size > left) size = left;
        sds given = sdsnewlen(input, size);
        input += size;
        left -= size;
        return given;
    }
    if (group == COMMAND_GROUP_STREAM && (strstr(name, "id") || !strcmp(name, "start") || !strcmp(name, "end") || !strcmp(name, "threshold")))
        return sdsnew(ids[first % COUNT(ids)]);
    if (!strcmp(name, "min") || !strcmp(name, "max")) return sdsnew(ends[first % COUNT(ends)]);
    first %= COUNT(strings);
    return first == 18 ? sdsnewlen("\xff\x00", 2) : sdsnew(strings[first]);
}

static sds key(serverCommandGroup group) {
    unsigned first = byte();
    if (first < 0xc0) {
        int fit[COUNT(keys)], count = 0;
        for (size_t at = 0; at < COUNT(keys); at++)
            if (keys[at].group == group) fit[count++] = (int)at;
        if (count) return sdsnew(keys[fit[first % count]].name);
    }
    return sdsnew(keys[first % COUNT(keys)].name);
}

static void argue(const serverCommandArg *argument, serverCommandGroup group) {
    if (argument->flags & CMD_ARG_OPTIONAL && byte() % 4 != 1) return;
    int count = 1;
    if (argument->flags & CMD_ARG_MULTIPLE) {
        /* As many IDs as streams. */
        count = !strcmp(argument->name, "id") && followed ? followed : 1 + (int)(byte() % 3);
        followed = count;
    }
    for (int each = 0; each < count; each++) {
        if (argument->token && (each == 0 || argument->flags & CMD_ARG_MULTIPLE_TOKEN)) add(sdsnew(argument->token));
        switch (argument->type) {
        case ARG_TYPE_STRING: add(string(argument->name, group)); break;
        case ARG_TYPE_INTEGER:
            if (!strncmp(argument->name, "num", 3)) number = arguments_count;
            add(sdsnew(PICK(integers)));
            break;
        case ARG_TYPE_DOUBLE: add(sdsnew(PICK(doubles))); break;
        case ARG_TYPE_KEY: add(key(group)); break;
        case ARG_TYPE_PATTERN: add(sdsnew(PICK(patterns))); break;
        case ARG_TYPE_UNIX_TIME: add(sdsnew(PICK(times))); break;
        case ARG_TYPE_PURE_TOKEN: break;
        case ARG_TYPE_ONEOF: argue(&argument->subargs[byte() % argument->num_args], group); break;
        case ARG_TYPE_BLOCK:
            for (int part = 0; part < argument->num_args; part++) argue(&argument->subargs[part], group);
            break;
        }
    }
    if (argument->flags & CMD_ARG_MULTIPLE && number >= 0 && number < arguments_count) {
        if (byte() % 16 != 15) {
            sdsfree(arguments[number]);
            arguments[number] = sdsfromlonglong(count);
        }
        number = -1;
    }
}

static bool allowed(const struct serverCommand *command) {
    if (command->flags & (CMD_ADMIN | CMD_ONLY_SENTINEL | CMD_PROTECTED)) return false;
    /* MIGRATE is for a network, and looks its host up in files of the disk. */
    return command->group != COMMAND_GROUP_SCRIPTING && command->group != COMMAND_GROUP_CLUSTER &&
           command->group != COMMAND_GROUP_SENTINEL && strcasecmp(command->declared_name, "migrate");
}

static void prepare(void) {
    extern struct serverCommand serverCommandTable[];
    int most = 0;
    for (int at = 0; serverCommandTable[at].declared_name; at++) {
        const struct serverCommand *one = &serverCommandTable[at], *sub = one->subcommands;
        if (commands_count + 64 > most) commands = zrealloc(commands, sizeof(*commands) * (most += 256));
        for (; sub && sub->declared_name; sub++)
            if (allowed(one) && allowed(sub)) {
                commands[commands_count].container = one;
                commands[commands_count++].command = sub;
            }
        if (one->subcommands || !allowed(one)) continue;
        commands[commands_count].container = NULL;
        commands[commands_count++].command = one;
    }
    for (size_t at = 0; at < COUNT(keys); at++) {
        robj *name = createStringObject(keys[at].name, strlen(keys[at].name));
        robj *value = lookupKeyReadWithFlags(server.db[0], name, LOOKUP_NOTOUCH);
        if (value) {
            rio dump;
            createDumpPayload(&dump, value, name, 0);
            /* Without its version and checksum, which `payload` puts there. */
            dumps[at] = dump.io.buffer.ptr;
            sdsrange(dumps[at], 0, -11);
        }
        decrRefCount(name);
    }
    fprintf(stderr, "drive: %d commands, %lld keys\n", commands_count, dbTotalServerKeyCount());
}

/* ---- Time ---- */

static bool stopped;
static monotime since_start, since_1970;

static monotime stopped_clock(void) { return since_start; }

int __wrap_gettimeofday(struct timeval *time, void *zone) {
    if (!stopped) return __real_gettimeofday(time, zone);
    time->tv_sec = (time_t)(since_1970 / 1000000);
    time->tv_usec = (suseconds_t)(since_1970 % 1000000);
    return 0;
}

time_t __wrap_time(time_t *time) {
    if (!stopped) return __real_time(time);
    time_t now = (time_t)(since_1970 / 1000000);
    if (time) *time = now;
    return now;
}

/* At the same time in every boot, so that an input's edges are the same in each. */
static void stop_time(void) {
    since_start = getMonotonicUs();
    since_1970 = 1800000000000000; /* 2027-01-15 */
    getMonotonicUs = stopped_clock;
    stopped = true;
}

static void pass_time(monotime step) {
    since_start += step;
    since_1970 += step;
}

/* ---- One step whenever the server is at rest ---- */

/* Whether time went on, and the server is to look what is due. */
static bool command(void) {
    unsigned first = byte();
    if (first >= 0xf8 && first < 0xfc) {
        static const monotime steps[] = {1000, 10000, 100000, 1000000, 10000000, 100000000, 3600000000};
        pass_time(PICK(steps));
        return true;
    }
    if (first >= 0xfc) {
        size_t size = byte();
        if (size > left) size = left;
        say(first % CLIENTS, (const char *)input, size);
        input += size;
        left -= size;
        return false;
    }
    unsigned which = byte();
    which = (which | byte() << 8) % commands_count;
    const struct serverCommand *container = commands[which].container, *chosen = commands[which].command;
    arguments_count = 0;
    number = -1;
    followed = 0;
    if (container) add(sdsnew(container->declared_name));
    add(sdsnew(chosen->declared_name));
    for (int at = 0; at < chosen->num_args; at++) argue(&chosen->args[at], chosen->group);
    sds all = sdscatprintf(sdsempty(), "*%d\r\n", arguments_count);
    for (int at = 0; at < arguments_count; at++) {
        all = sdscatprintf(all, "$%zu\r\n", sdslen(arguments[at]));
        all = sdscatsds(all, arguments[at]);
        all = sdscatlen(all, "\r\n", 2);
        sdsfree(arguments[at]);
    }
    say(first % CLIENTS, all, sdslen(all));
    sdsfree(all);
    return false;
}

static bool step(void) {
    static FILE *state;
    static char line[4096];
    static long long errors;
    static bool made;
    if (!commands) {
        if (!state && !(state = fopen("state", "r"))) {
            perror("drive: state");
            exit(1);
        }
        if (!stopped) stop_time();
        if (server.stat_total_error_replies) {
            fprintf(stderr, "drive: an error for %s", line);
            exit(1);
        }
        while (fgets(line, sizeof(line), state)) {
            if (line[0] < '0' || line[0] >= '0' + CLIENTS) continue;
            say(line[0] - '0', line + 2, strlen(line + 2));
            return false;
        }
        fclose(state);
        __asan_set_error_report_callback(harness_found);
        prepare();
        /* What was due is done, and the next is due as long after READY in every boot. */
        pass_time(1000000);
        return true;
    }
    if (made) harness_called(server.stat_total_error_replies == errors);
    made = left != 0;
    if (!made) {
        input = harness_next(&left);
        made = left != 0;
        if (!made) return false;
    }
    errors = server.stat_total_error_replies;
    return command();
}

int __wrap_epoll_wait(int fd, struct epoll_event *events, int most, int timeout) {
    for (;;) {
        int ready = __real_epoll_wait(fd, events, most, 0);
        if (ready || !timeout) return ready;
        if (heard()) continue;
        /* What it gave its other threads to do is part of the command. */
        int busy = 0;
        for (int job = 0; job < BIO_NUM_OPS; job++) busy |= bioPendingJobsOfType(job) != 0;
        if (busy) {
            sched_yield();
            continue;
        }
        if (step()) return 0;
    }
}

#pragma clang attribute pop
