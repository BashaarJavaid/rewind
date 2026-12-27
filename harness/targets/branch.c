// The smallest target with something to see: a branch, a loop, and every way for a target to end.
#include <signal.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static volatile unsigned sink;

__attribute__((noinline)) static unsigned deeper(unsigned depth) {
	volatile char page[4096];
	page[depth % sizeof(page)] = (char)depth;
	return depth ? deeper(depth + 1) + page[7] : 0;
}

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
#define IS(word) (size >= sizeof(word) - 1 && !memcmp(data, word, sizeof(word) - 1))
	if (IS("crash"))
		abort();
	if (IS("null"))
		*(volatile int *)(uintptr_t)sink = 1;
	if (IS("overflow"))
		sink += deeper(1);
	if (IS("trap"))
		__asm__ volatile("int3");
	if (IS("sys"))
		raise(SIGSYS);
	if (IS("exit"))
		exit(3);
	if (IS("_exit"))
		_exit(4);
	if (IS("kill"))
		raise(SIGKILL);
	if (size && data[0] == 'a')
		sink += 1;
	else
		for (size_t i = 0; i < size; i++)
			sink += data[i];
	return 0;
}
