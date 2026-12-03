#ifndef KERNEL_REVIEW_DEMO_H
#define KERNEL_REVIEW_DEMO_H

typedef struct {
    unsigned int head;
    unsigned int tail;
    unsigned int values[8];
} DemoQueue;

static inline unsigned int demo_capacity(void) {
    return 8u;
}

int demo_push(DemoQueue *queue, unsigned int value);

#endif
