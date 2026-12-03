/*
 * kfifo_chardev.c —— 教学用内核字符设备驱动（单文件自包含）
 *
 * 功能：以 2 的幂容量环形缓冲区实现字节流 FIFO 字符设备，
 *       对外提供 open / release / read / write / ioctl 五个入口。
 *
 * 并发模型：
 *   - fifo.lock   : 自旋锁，保护缓冲区 head / tail / used 三个索引；
 *   - state_lock  : 自旋锁，保护 opened / mode / 统计计数；
 *   - refs        : 原子引用计数，管理设备对象生命周期；
 *   - g_kchar_lock: 自旋锁，保护模块级设备指针，避免 init 与 exit 竞争。
 *   自旋锁只能覆盖极短临界区，内部不得睡眠，这是内核态的基本约束。
 *
 * 内存模型：
 *   - 设备对象与 FIFO 缓冲区均来自 kmalloc，任何失败路径都必须回滚；
 *   - 用户态数据经 copy_from_user / copy_to_user 做一次内核中转拷贝；
 *   - 释放顺序：先摘除全局指针，再释放 FIFO 缓冲区，最后释放设备对象。
 *
 * 说明：本文件是教学分析样例，下方的内核接口原型仅用于静态分析，
 *       不构成完整的 Linux 内核构建上下文，不能据此证明内核正确性。
 */

#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
#include <limits.h>
#include <string.h>

/* ==================== 教学用内核接口声明 ==================== */

void *kmalloc(size_t size, unsigned int flags);
void kfree(const void *ptr);
unsigned long copy_from_user(void *to, const void *from, unsigned long n);
unsigned long copy_to_user(void *to, const void *from, unsigned long n);

/* ==================== 常量与错误码 ==================== */

/* 分配标志：教学占位，真实内核使用 GFP_KERNEL / GFP_ATOMIC 等宏 */
#define KCHAR_ALLOC_NOWAIT   0U

#define KCHAR_NAME_MAX       32U
#define KFIFO_CAPACITY       4096U
#define KCHAR_BOUNCE_MAX     256U
#define KCHAR_MAGIC          0x4B434846U

#define K_OK                 0
#define K_EINVAL            (-22)
#define K_EFAULT            (-14)
#define K_ENOMEM            (-12)
#define K_EBUSY             (-16)
#define K_ENODEV            (-19)
#define K_EOVERFLOW         (-75)

/* 写入策略：缓冲区满时的行为 */
#define KCHAR_MODE_BLOCK     0U   /* 返回部分写入量，由调用者重试 */
#define KCHAR_MODE_DROP      1U   /* 丢弃剩余数据并计入丢弃统计 */

/* ioctl 命令码 */
#define KCHAR_IOC_RESET      0x01U
#define KCHAR_IOC_GETSTAT    0x02U
#define KCHAR_IOC_SETMODE    0x03U

/* ==================== 自旋锁 ==================== */

typedef struct {
    volatile int locked;
} kspinlock_t;

static void kspin_init(kspinlock_t *lock) {
    lock->locked = 0;
}

static void kspin_lock(kspinlock_t *lock) {
    /*
     * 测试并设置（test-and-set）自旋：首次原子交换失败即说明有竞争者，
     * 内层循环改用普通读取，减少缓存行一致性流量，对应内核的 cpu_relax()。
     * acquire 语义保证临界区内的读写不会被重排到加锁之前。
     */
    while (__atomic_exchange_n(&lock->locked, 1, __ATOMIC_ACQUIRE) != 0) {
        while (__atomic_load_n(&lock->locked, __ATOMIC_RELAXED) != 0) {
            /* 空转等待锁持有者释放 */
        }
    }
}

static void kspin_unlock(kspinlock_t *lock) {
    /* release 语义保证临界区内的写操作先于解锁对其它 CPU 可见 */
    __atomic_store_n(&lock->locked, 0, __ATOMIC_RELEASE);
}

/* ==================== 引用计数 ==================== */

typedef struct {
    volatile int count;
} kref_t;

static void kref_init(kref_t *ref, int value) {
    __atomic_store_n(&ref->count, value, __ATOMIC_RELEASE);
}

static void kref_get(kref_t *ref) {
    (void)__atomic_add_fetch(&ref->count, 1, __ATOMIC_RELAXED);
}

static int kref_read(kref_t *ref) {
    return __atomic_load_n(&ref->count, __ATOMIC_ACQUIRE);
}

/* 返回 1 表示计数已经归零，调用者负责释放对象 */
static int kref_put(kref_t *ref) {
    return __atomic_sub_fetch(&ref->count, 1, __ATOMIC_ACQ_REL) == 0 ? 1 : 0;
}

/* ==================== 环形缓冲区 ==================== */

typedef struct {
    uint8_t *buffer;
    size_t capacity;
    size_t head;    /* 下一个写入位置 */
    size_t tail;    /* 下一个读取位置 */
    size_t used;    /* 当前有效字节数 */
    kspinlock_t lock;
} kfifo_t;

/*
 * 初始化 FIFO。调用者必须保证 fifo 指向的内存已经清零或从未使用，
 * 否则旧缓冲区指针会被覆盖而泄漏。容量必须是大于 1 的 2 的幂，
 * 这样索引回绕可以用按位与代替取模，避免除法指令。
 */
static int kfifo_init(kfifo_t *fifo, size_t capacity) {
    if (fifo == NULL) {
        return K_EINVAL;
    }
    if (capacity < 2U || (capacity & (capacity - 1U)) != 0U) {
        return K_EINVAL;
    }

    fifo->buffer = (uint8_t *)kmalloc(capacity, KCHAR_ALLOC_NOWAIT);
    if (fifo->buffer == NULL) {
        return K_ENOMEM;
    }
    fifo->capacity = capacity;
    fifo->head = 0U;
    fifo->tail = 0U;
    fifo->used = 0U;
    kspin_init(&fifo->lock);
    return K_OK;
}

static void kfifo_destroy(kfifo_t *fifo) {
    if (fifo == NULL) {
        return;
    }
    if (fifo->buffer != NULL) {
        kfree(fifo->buffer);
        fifo->buffer = NULL;
    }
    fifo->capacity = 0U;
    fifo->head = 0U;
    fifo->tail = 0U;
    fifo->used = 0U;
}

/* 调用者必须持有 fifo->lock */
static size_t kfifo_write_locked(kfifo_t *fifo, const uint8_t *src, size_t len) {
    size_t space = fifo->capacity - fifo->used;
    size_t n = (len < space) ? len : space;
    if (n == 0U) {
        return 0U;
    }

    /* 第一段：从 head 到缓冲区末尾；第二段：回绕到开头 */
    size_t first = fifo->capacity - fifo->head;
    if (first > n) {
        first = n;
    }
    memcpy(fifo->buffer + fifo->head, src, first);
    if (n > first) {
        memcpy(fifo->buffer, src + first, n - first);
    }
    fifo->head = (fifo->head + n) & (fifo->capacity - 1U);
    fifo->used += n;
    return n;
}

/* 调用者必须持有 fifo->lock */
static size_t kfifo_read_locked(kfifo_t *fifo, uint8_t *dst, size_t len) {
    size_t n = (len < fifo->used) ? len : fifo->used;
    if (n == 0U) {
        return 0U;
    }

    size_t first = fifo->capacity - fifo->tail;
    if (first > n) {
        first = n;
    }
    memcpy(dst, fifo->buffer + fifo->tail, first);
    if (n > first) {
        memcpy(dst + first, fifo->buffer, n - first);
    }
    fifo->tail = (fifo->tail + n) & (fifo->capacity - 1U);
    fifo->used -= n;
    return n;
}

/* 调用者必须持有 fifo->lock；只查看不消费，供 peek 后提交使用 */
static size_t kfifo_peek_locked(const kfifo_t *fifo, uint8_t *dst, size_t len) {
    size_t n = (len < fifo->used) ? len : fifo->used;
    if (n == 0U) {
        return 0U;
    }

    size_t first = fifo->capacity - fifo->tail;
    if (first > n) {
        first = n;
    }
    memcpy(dst, fifo->buffer + fifo->tail, first);
    if (n > first) {
        memcpy(dst + first, fifo->buffer, n - first);
    }
    return n;
}

/* 调用者必须持有 fifo->lock；确认消费 n 字节 */
static void kfifo_commit_locked(kfifo_t *fifo, size_t n) {
    if (n > fifo->used) {
        n = fifo->used;
    }
    fifo->tail = (fifo->tail + n) & (fifo->capacity - 1U);
    fifo->used -= n;
}

static size_t kfifo_write(kfifo_t *fifo, const uint8_t *src, size_t len) {
    if (fifo == NULL || fifo->buffer == NULL || src == NULL) {
        return 0U;
    }
    kspin_lock(&fifo->lock);
    size_t n = kfifo_write_locked(fifo, src, len);
    kspin_unlock(&fifo->lock);
    return n;
}

static size_t kfifo_read(kfifo_t *fifo, uint8_t *dst, size_t len) {
    if (fifo == NULL || fifo->buffer == NULL || dst == NULL) {
        return 0U;
    }
    kspin_lock(&fifo->lock);
    size_t n = kfifo_read_locked(fifo, dst, len);
    kspin_unlock(&fifo->lock);
    return n;
}

static size_t kfifo_used(kfifo_t *fifo) {
    if (fifo == NULL) {
        return 0U;
    }
    kspin_lock(&fifo->lock);
    size_t n = fifo->used;
    kspin_unlock(&fifo->lock);
    return n;
}

/* ==================== 设备结构 ==================== */

typedef struct {
    uint64_t bytes_written;
    uint64_t bytes_read;
    uint64_t dropped_bytes;
    uint64_t ioctl_calls;
    uint64_t buffered_bytes;
    uint64_t capacity;
    unsigned int mode;
} kchar_stat_t;

typedef struct {
    uint32_t magic;
    char name[KCHAR_NAME_MAX];
    kfifo_t fifo;
    kref_t refs;
    kspinlock_t state_lock;
    bool opened;
    unsigned int mode;
    uint64_t bytes_written;
    uint64_t bytes_read;
    uint64_t dropped_bytes;
    uint64_t ioctl_calls;
} kchar_dev_t;

/*
 * g_kchar_dev 发布之后即可被其它 CPU 看到，因此 init / exit 对它的
 * 读写都必须持有 g_kchar_lock；open 路径在同一把锁下完成取指针与加引用，
 * 避免 exit 释放对象后仍被使用。
 */
static kchar_dev_t *g_kchar_dev = NULL;
static kspinlock_t g_kchar_lock = { 0 };

/* ==================== 设备生命周期 ==================== */

static int kchar_dev_create(const char *name, kchar_dev_t **out_dev) {
    if (name == NULL || out_dev == NULL) {
        return K_EINVAL;
    }

    size_t name_len = strlen(name);
    if (name_len == 0U || name_len >= (size_t)KCHAR_NAME_MAX) {
        return K_EINVAL;
    }

    kchar_dev_t *dev = (kchar_dev_t *)kmalloc(sizeof(*dev), KCHAR_ALLOC_NOWAIT);
    if (dev == NULL) {
        return K_ENOMEM;
    }
    /* 先清零，保证 kfifo_init 看到的缓冲区指针为 NULL，失败路径也安全 */
    memset(dev, 0, sizeof(*dev));

    size_t i = 0U;
    for (; i < name_len; ++i) {
        dev->name[i] = name[i];
    }
    dev->name[i] = '\0';

    int ret = kfifo_init(&dev->fifo, (size_t)KFIFO_CAPACITY);
    if (ret != K_OK) {
        kfree(dev);
        return ret;
    }

    kspin_init(&dev->state_lock);
    kref_init(&dev->refs, 1);   /* 1 表示模块自身持有的引用 */
    dev->opened = false;
    dev->mode = KCHAR_MODE_BLOCK;
    dev->magic = KCHAR_MAGIC;
    dev->bytes_written = 0U;
    dev->bytes_read = 0U;
    dev->dropped_bytes = 0U;
    dev->ioctl_calls = 0U;

    *out_dev = dev;
    return K_OK;
}

static void kchar_dev_destroy(kchar_dev_t *dev) {
    if (dev == NULL) {
        return;
    }
    if (dev->magic != KCHAR_MAGIC) {
        return;   /* 双重释放的保护，避免重复 kfree */
    }
    dev->magic = 0U;
    kfifo_destroy(&dev->fifo);
    kfree(dev);
}

/* 从全局表取设备并增加引用；返回 NULL 表示设备未注册 */
static kchar_dev_t *kchar_get_device(void) {
    kspin_lock(&g_kchar_lock);
    kchar_dev_t *dev = g_kchar_dev;
    if (dev != NULL) {
        kref_get(&dev->refs);
    }
    kspin_unlock(&g_kchar_lock);
    return dev;
}

static void kchar_put_device(kchar_dev_t *dev) {
    if (dev == NULL) {
        return;
    }
    if (kref_put(&dev->refs)) {
        kchar_dev_destroy(dev);
    }
}

/* ==================== 文件操作入口 ==================== */

static int kchar_open(kchar_dev_t *dev) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }

    kspin_lock(&dev->state_lock);
    if (dev->opened) {
        kspin_unlock(&dev->state_lock);
        return K_EBUSY;   /* 本驱动按独占设备建模 */
    }
    dev->opened = true;
    kspin_unlock(&dev->state_lock);
    return K_OK;
}

static int kchar_release(kchar_dev_t *dev) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }

    kspin_lock(&dev->state_lock);
    if (!dev->opened) {
        kspin_unlock(&dev->state_lock);
        return K_EINVAL;
    }
    dev->opened = false;
    kspin_unlock(&dev->state_lock);
    return K_OK;
}

static int kchar_file_open(kchar_dev_t **out_dev) {
    if (out_dev == NULL) {
        return K_EINVAL;
    }

    kchar_dev_t *dev = kchar_get_device();
    if (dev == NULL) {
        return K_ENODEV;
    }

    int ret = kchar_open(dev);
    if (ret != K_OK) {
        kchar_put_device(dev);
        return ret;
    }

    *out_dev = dev;
    return K_OK;
}

static int kchar_file_close(kchar_dev_t *dev) {
    if (dev == NULL) {
        return K_EINVAL;
    }
    int ret = kchar_release(dev);
    kchar_put_device(dev);
    return ret;
}

/* ==================== 读写 ==================== */

static long kchar_write(kchar_dev_t *dev, const uint8_t *src, size_t len) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }
    if (src == NULL) {
        return K_EFAULT;
    }
    if (len > (size_t)INT_MAX) {
        return K_EOVERFLOW;   /* read / write 的长度上限受 ssize_t 约束 */
    }
    if (len == 0U) {
        return 0L;
    }

    size_t written = kfifo_write(&dev->fifo, src, len);

    kspin_lock(&dev->state_lock);
    unsigned int mode = dev->mode;
    dev->bytes_written += (uint64_t)written;
    if (written < len && mode == KCHAR_MODE_DROP) {
        dev->dropped_bytes += (uint64_t)(len - written);
    }
    kspin_unlock(&dev->state_lock);

    if (mode == KCHAR_MODE_DROP) {
        /* 丢弃模式下语义上视为全部接收，剩余部分已计入丢弃统计 */
        return (long)len;
    }
    /* 阻塞模式返回部分写入量，由调用者决定是否重试剩余数据 */
    return (long)written;
}

static long kchar_read(kchar_dev_t *dev, uint8_t *dst, size_t len) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }
    if (dst == NULL) {
        return K_EFAULT;
    }
    if (len > (size_t)INT_MAX) {
        return K_EOVERFLOW;
    }
    if (len == 0U) {
        return 0L;
    }

    size_t n = kfifo_read(&dev->fifo, dst, len);

    kspin_lock(&dev->state_lock);
    dev->bytes_read += (uint64_t)n;
    kspin_unlock(&dev->state_lock);

    return (long)n;
}

/*
 * 用户态写入口：先整段拷到内核栈上中转缓冲区，拷贝失败时直接返回，
 * 绝不使用未完整拷贝的数据。栈上缓冲区固定 256 字节，避免内核栈溢出。
 */
static long kchar_write_user(kchar_dev_t *dev, const void *user_src, size_t len) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }
    if (user_src == NULL) {
        return K_EFAULT;
    }
    if (len == 0U) {
        return 0L;
    }
    if (len > (size_t)KCHAR_BOUNCE_MAX) {
        return K_EINVAL;
    }

    uint8_t bounce[KCHAR_BOUNCE_MAX];
    unsigned long not_copied = copy_from_user(bounce, user_src, (unsigned long)len);
    if (not_copied != 0UL) {
        return K_EFAULT;
    }
    return kchar_write(dev, bounce, len);
}

/*
 * 用户态读入口采用 peek -> copy_to_user -> commit 三段式：
 * 只有拷贝成功才推进 tail，拷贝失败时数据仍留在缓冲区，不会丢数据。
 */
static long kchar_read_user(kchar_dev_t *dev, void *user_dst, size_t len) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }
    if (user_dst == NULL) {
        return K_EFAULT;
    }
    if (len == 0U) {
        return 0L;
    }
    if (len > (size_t)KCHAR_BOUNCE_MAX) {
        return K_EINVAL;
    }

    uint8_t bounce[KCHAR_BOUNCE_MAX];
    size_t n = 0U;

    kspin_lock(&dev->fifo.lock);
    n = kfifo_peek_locked(&dev->fifo, bounce, len);
    kspin_unlock(&dev->fifo.lock);

    if (n == 0U) {
        return 0L;
    }

    unsigned long not_copied = copy_to_user(user_dst, bounce, (unsigned long)n);
    if (not_copied != 0UL) {
        return K_EFAULT;
    }

    kspin_lock(&dev->fifo.lock);
    kfifo_commit_locked(&dev->fifo, n);
    kspin_unlock(&dev->fifo.lock);

    kspin_lock(&dev->state_lock);
    dev->bytes_read += (uint64_t)n;
    kspin_unlock(&dev->state_lock);

    return (long)n;
}

/* ==================== ioctl ==================== */

static long kchar_ioctl(kchar_dev_t *dev, unsigned int cmd, void *arg) {
    if (dev == NULL || dev->magic != KCHAR_MAGIC) {
        return K_ENODEV;
    }

    kspin_lock(&dev->state_lock);
    dev->ioctl_calls += 1U;
    kspin_unlock(&dev->state_lock);

    switch (cmd) {
    case KCHAR_IOC_RESET: {
        kspin_lock(&dev->fifo.lock);
        dev->fifo.head = 0U;
        dev->fifo.tail = 0U;
        dev->fifo.used = 0U;
        kspin_unlock(&dev->fifo.lock);

        kspin_lock(&dev->state_lock);
        dev->mode = KCHAR_MODE_BLOCK;
        kspin_unlock(&dev->state_lock);
        return (long)K_OK;
    }
    case KCHAR_IOC_GETSTAT: {
        if (arg == NULL) {
            return K_EFAULT;
        }

        /*
         * 先在自旋锁内把统计值快照到本地结构，解锁后再写回调用者内存：
         * 自旋锁临界区不得睡眠，而访问调用者地址可能触发缺页。
         * arg 按内核地址处理，真实驱动写回用户态时应改用 copy_to_user。
         */
        kchar_stat_t snapshot;

        size_t buffered = kfifo_used(&dev->fifo);

        kspin_lock(&dev->state_lock);
        snapshot.bytes_written = dev->bytes_written;
        snapshot.bytes_read = dev->bytes_read;
        snapshot.dropped_bytes = dev->dropped_bytes;
        snapshot.ioctl_calls = dev->ioctl_calls;
        snapshot.mode = dev->mode;
        kspin_unlock(&dev->state_lock);

        snapshot.buffered_bytes = (uint64_t)buffered;
        snapshot.capacity = (uint64_t)KFIFO_CAPACITY;

        *(kchar_stat_t *)arg = snapshot;
        return (long)K_OK;
    }
    case KCHAR_IOC_SETMODE: {
        unsigned long mode = (unsigned long)(uintptr_t)arg;
        if (mode != (unsigned long)KCHAR_MODE_BLOCK &&
            mode != (unsigned long)KCHAR_MODE_DROP) {
            return K_EINVAL;
        }
        kspin_lock(&dev->state_lock);
        dev->mode = (unsigned int)mode;
        kspin_unlock(&dev->state_lock);
        return (long)K_OK;
    }
    default:
        return K_EINVAL;
    }
}

/* ==================== 模块初始化与卸载 ==================== */

/* 对应 module_init 注册的入口，返回 0 表示加载成功 */
static int kchar_module_init(void) {
    kspin_init(&g_kchar_lock);

    kchar_dev_t *dev = NULL;
    int ret = kchar_dev_create("kfifo0", &dev);
    if (ret != K_OK) {
        return ret;
    }

    kspin_lock(&g_kchar_lock);
    if (g_kchar_dev != NULL) {
        kspin_unlock(&g_kchar_lock);
        kchar_dev_destroy(dev);
        return K_EBUSY;   /* 已经有实例注册，回滚新分配的对象 */
    }
    g_kchar_dev = dev;
    kspin_unlock(&g_kchar_lock);

    return K_OK;
}

/*
 * 对应 module_exit 的卸载路径。Linux 的 module_exit 返回 void，
 * 卸载前的引用检查由模块引用计数完成；这里返回 int 以便自检观察。
 */
static int kchar_module_exit(void) {
    kspin_lock(&g_kchar_lock);
    kchar_dev_t *dev = g_kchar_dev;
    if (dev == NULL) {
        kspin_unlock(&g_kchar_lock);
        return K_ENODEV;
    }
    if (kref_read(&dev->refs) > 1) {
        /* 仍有打开的文件描述符持有引用，卸载会造成释放后使用 */
        kspin_unlock(&g_kchar_lock);
        return K_EBUSY;
    }
    g_kchar_dev = NULL;
    kspin_unlock(&g_kchar_lock);

    if (kref_put(&dev->refs)) {
        kchar_dev_destroy(dev);
    }
    return K_OK;
}

/* ==================== 自检 ==================== */

static bool kchar_bytes_equal(const uint8_t *a, const uint8_t *b, size_t len) {
    if (a == NULL || b == NULL) {
        return false;
    }
    for (size_t i = 0U; i < len; ++i) {
        if (a[i] != b[i]) {
            return false;
        }
    }
    return true;
}

/*
 * 覆盖两条关键路径：
 *   1. 基本写入后读出，验证数据一致性；
 *   2. 写满、读一半、再写满，强制跨缓冲区末尾的回绕拷贝。
 * 全部资源在 cleanup 统一释放，任何中间失败都不会泄漏。
 */
static int kchar_selftest(void) {
    int ret = K_OK;
    kchar_dev_t *dev = NULL;
    uint8_t *fill = NULL;
    uint8_t *drain = NULL;

    ret = kchar_dev_create("selftest0", &dev);
    if (ret != K_OK) {
        return ret;
    }

    const uint8_t pattern[3] = { 0xA1U, 0xB2U, 0xC3U };
    uint8_t out[3] = { 0U, 0U, 0U };

    if (kchar_write(dev, pattern, sizeof(pattern)) != (long)sizeof(pattern)) {
        ret = -1;
        goto cleanup;
    }
    if (kchar_read(dev, out, sizeof(out)) != (long)sizeof(out)) {
        ret = -2;
        goto cleanup;
    }
    if (!kchar_bytes_equal(out, pattern, sizeof(pattern))) {
        ret = -3;
        goto cleanup;
    }

    fill = (uint8_t *)kmalloc((size_t)KFIFO_CAPACITY, KCHAR_ALLOC_NOWAIT);
    drain = (uint8_t *)kmalloc((size_t)KFIFO_CAPACITY, KCHAR_ALLOC_NOWAIT);
    if (fill == NULL || drain == NULL) {
        ret = K_ENOMEM;
        goto cleanup;
    }
    for (size_t i = 0U; i < (size_t)KFIFO_CAPACITY; ++i) {
        fill[i] = (uint8_t)(i & 0xFFU);
    }

    size_t half = (size_t)KFIFO_CAPACITY / 2U;
    if (kchar_write(dev, fill, (size_t)KFIFO_CAPACITY) != (long)KFIFO_CAPACITY) {
        ret = -4;
        goto cleanup;
    }
    if (kchar_read(dev, drain, half) != (long)half) {
        ret = -5;
        goto cleanup;
    }
    if (kchar_write(dev, fill, half) != (long)half) {
        ret = -6;
        goto cleanup;
    }
    if (kchar_read(dev, drain, (size_t)KFIFO_CAPACITY) != (long)KFIFO_CAPACITY) {
        ret = -7;
        goto cleanup;
    }

    /* 回绕后的期望顺序：填充后半段在前，前半段在后 */
    if (!kchar_bytes_equal(drain, fill + half, half)) {
        ret = -8;
        goto cleanup;
    }
    if (!kchar_bytes_equal(drain + half, fill, half)) {
        ret = -9;
        goto cleanup;
    }

cleanup:
    kfree(drain);
    kfree(fill);
    kchar_dev_destroy(dev);
    return ret;
}
