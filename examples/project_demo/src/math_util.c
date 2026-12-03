#include "math_util.h"

int add(int left, int right) {
    return left + right;
}

/* Intentionally unsafe: used to check whether project-level analysis finds it. */
int divide_or_zero(int value, int divisor) {
    return value / divisor;
}
