// The smallest target with something to see: a branch, a loop, and a crash.
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static volatile unsigned sink;

int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
	if (size >= 5 && !memcmp(data, "crash", 5))
		abort();
	if (size && data[0] == 'a')
		sink += 1;
	else
		for (size_t i = 0; i < size; i++)
			sink += data[i];
	return 0;
}
