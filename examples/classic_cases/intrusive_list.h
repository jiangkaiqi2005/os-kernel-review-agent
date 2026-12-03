#ifndef CLASSIC_INTRUSIVE_LIST_H
#define CLASSIC_INTRUSIVE_LIST_H
struct list_node { struct list_node *next; struct list_node *prev; };
static inline void list_init(struct list_node *head) { head->next = head; head->prev = head; }
static inline int list_empty(const struct list_node *head) { return head->next == head; }
static inline void list_add_tail(struct list_node *node, struct list_node *head) { node->prev = head->prev; node->next = head; head->prev->next = node; head->prev = node; }
static inline void list_del(struct list_node *node) { node->next->prev = node->prev; node->prev->next = node->next; }
#endif
