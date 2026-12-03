#include <stdlib.h>
int allocate_buffer(void) {
    int *buffer = malloc(64 * sizeof(int));
    if (buffer == NULL) return -1;
    buffer[0] = 42;
    return buffer[0]; /* Missing free(buffer). */
}
