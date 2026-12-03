#include "../include/event_queue.h"
int drain_one(struct event_queue *queue) { struct event *event = queue_pop(queue); return event->value; }
int main(void) { struct event_queue queue; queue_init(&queue); return drain_one(&queue); }
