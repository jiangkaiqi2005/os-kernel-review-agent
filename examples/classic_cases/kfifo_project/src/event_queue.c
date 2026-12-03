#include "../include/event_queue.h"
void queue_init(struct event_queue *queue) { list_init(&queue->head); queue->count = 0; }
void queue_push(struct event_queue *queue, struct event *event) { list_add_tail(&event->link, &queue->head); queue->count++; }
/* Deliberate classic bug: removed node is returned without clearing its links. */
struct event *queue_pop(struct event_queue *queue) {
    struct list_node *node;
    if (list_empty(&queue->head)) return 0;
    node = queue->head.next; list_del(node); queue->count--;
    return (struct event *)node;
}
