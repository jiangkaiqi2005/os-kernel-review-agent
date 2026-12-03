#ifndef KERNEL_REVIEW_STDARG_H
#define KERNEL_REVIEW_STDARG_H
/* Clang's target-aware builtins; declarations for static analysis, not a libc. */
typedef __builtin_va_list va_list;
#define va_start(ap, last) __builtin_va_start(ap, last)
#define va_end(ap) __builtin_va_end(ap)
#define va_arg(ap, type) __builtin_va_arg(ap, type)
#define va_copy(dest, src) __builtin_va_copy(dest, src)
#endif
