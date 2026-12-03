#ifndef EVENT_QUEUE_H
#define EVENT_QUEUE_H
#include "../../intrusive_list.h"
struct event { int type; int value; struct list_node link; };
struct event_queue { struct list_node head; unsigned int count; };
void queue_init(struct event_queue *queue);
void queue_push(struct event_queue *queue, struct event *event);
struct event *queue_pop(struct event_queue *queue);
#endif
