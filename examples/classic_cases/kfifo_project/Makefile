CC ?= gcc
CFLAGS ?= -Wall -Wextra -Iinclude
TARGET := event_queue_demo
$(TARGET): src/event_queue.c src/driver_sim.c include/event_queue.h
	$(CC) $(CFLAGS) src/event_queue.c src/driver_sim.c -o $(TARGET)
clean:
	rm -f $(TARGET)
