/*
 * The view's check: a target that writes one byte to each of exactly so many pages of one region. An input is a letter
 * for the region, then how many pages in 4 bytes, the lowest first. All but those of `n` are there before READY.
 *   h heap    f a file    a anonymous    s stack    n memory mapped only now, which the view cannot know whose it is
 *   e heap, every other page of it
 */
#define _GNU_SOURCE
#include <alloca.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

#define PAGE 4096L
#define PAGES 10240L
#define STACK_PAGES 1024L

static char *heap, *file, *anonymous;

static void check(int good) {
    if (!good) abort();
}

static void touch(volatile char *at, long pages, char value) {
    for (long page = 0; page < pages; page++) at[page * PAGE] = value;
}

__attribute__((noinline)) static void stack(long pages, char value) {
    touch((volatile char *)alloca(pages * PAGE), pages, value);
}

/* In the child that the harness makes for the target: a page written before that is copied when it is written again. */
static void start(void) {
    heap = sbrk(PAGES * PAGE);
    check(heap != (void *)-1);
    int fd = open("/tmp/view-check", O_RDWR | O_CREAT, 0600);
    check(fd >= 0 && !ftruncate(fd, PAGES * PAGE));
    file = mmap(NULL, PAGES * PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    /* PROT_EXEC: a mapping of its own, which no other is joined to. */
    anonymous = mmap(NULL, PAGES * PAGE, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    check(file != MAP_FAILED && anonymous != MAP_FAILED);
    touch(heap, PAGES, 1);
    touch(file, PAGES, 1);
    touch(anonymous, PAGES, 1);
    stack(STACK_PAGES, 1);
}

__attribute__((constructor)) static void prepare(void) { check(!pthread_atfork(NULL, NULL, start)); }

int LLVMFuzzerTestOneInput(const uint8_t *input, size_t size) {
    uint32_t pages = 0;
    if (size != 5) return 0;
    memcpy(&pages, input + 1, 4);
    if (pages > (input[0] == 's' ? STACK_PAGES : PAGES)) return 0;
    switch (input[0]) {
    case 'h': touch(heap, pages, 2); break;
    case 'e':
        for (uint32_t page = 0; page < pages && page < PAGES / 2; page++) touch(heap + 2 * page * PAGE, 1, 2);
        break;
    case 'f': touch(file, pages, 2); break;
    case 'a': touch(anonymous, pages, 2); break;
    case 's': stack(pages, 2); break;
    case 'n': touch(mmap(NULL, PAGES * PAGE, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), pages, 2);
    }
    return 0;
}
