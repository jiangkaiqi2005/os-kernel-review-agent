CC ?= clang
CFLAGS ?= -Wall -Wextra -Iinclude

demo: src/main.c src/math_util.c include/math_util.h
	$(CC) $(CFLAGS) src/main.c src/math_util.c -o demo

clean:
	rm -f demo
