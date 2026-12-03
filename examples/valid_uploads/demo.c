#include "demo.h"

int demo_push(DemoQueue *queue, unsigned int value) {
    if (queue == 0 || queue->tail - queue->head >= demo_capacity()) {
        return -1;
    }
    queue->values[queue->tail % demo_capacity()] = value;
    ++queue->tail;
    return 0;
}

/* ELF metadata for the binary-only .ko structure-check example. */
__attribute__((section(".modinfo"), used))
static const char demo_module_license[] = "license=GPL";
