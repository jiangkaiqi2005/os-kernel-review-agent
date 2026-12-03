/* Classic kernel-style error path: unchecked allocation before dereference. */
struct task_record { int pid; int state; };
extern void *kmalloc(unsigned long size);
int register_task(int pid) {
    struct task_record *record = (struct task_record *)kmalloc(sizeof(*record));
    record->pid = pid;
    record->state = 1;
    return record->state;
}
