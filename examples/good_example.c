#include <stdlib.h>
int sum_buffer(int count) {
    if (count <= 0 || count > 1024) return -1;
    int *buffer = calloc((size_t)count, sizeof(int));
    if (buffer == NULL) return -1;
    int sum = 0;
    for (int i = 0; i < count; ++i) {
        buffer[i] = i;
        sum += buffer[i];
    }
    free(buffer);
    return sum;
}
