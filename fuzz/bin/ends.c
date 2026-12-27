/* A target that ends in the ways the fuzz loop has to live through: see check. */
#define _GNU_SOURCE
#include <fcntl.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
#define IS(word) (size >= sizeof(word) - 1 && !memcmp(data, word, sizeof(word) - 1))
    if (IS("crash")) abort();
    if (IS("hang"))
        for (volatile int on = 1; on;) {}
    /* The guest's kernel panics, by its own magic key. */
    if (IS("panic")) {
        int keys = open("/proc/sysrq-trigger", O_WRONLY);
        if (keys < 0 || write(keys, "c", 1) != 1) exit(1);
    }
    /* What is on a disk is not put back: the rewind is refused. */
    if (IS("disk")) {
        static _Alignas(4096) char block[4096];
        int disk = open("/dev/vda", O_RDONLY | O_DIRECT);
        if (disk < 0 || read(disk, block, sizeof(block)) < 0) exit(2);
    }
    return 0;
}
