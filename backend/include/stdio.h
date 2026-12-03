#ifndef REVIEW_STDIO_H
#define REVIEW_STDIO_H
#include <stddef.h>
typedef struct ReviewFile FILE;
FILE *fopen(const char *, const char *);
int fclose(FILE *);
int printf(const char *, ...);
int fprintf(FILE *, const char *, ...);
int puts(const char *);
size_t fread(void *, size_t, size_t, FILE *);
size_t fwrite(const void *, size_t, size_t, FILE *);
#endif
