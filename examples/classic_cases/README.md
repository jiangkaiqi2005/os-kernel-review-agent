# 经典操作系统代码案例

本目录用于课堂演示和验收。上传时每次选择一个文件即可。

- `classic_null_deref.c`：内核风格分配后未判空，测试空指针解引用路径。
- `linux_kfifo_chardev.c`：较完整的 Linux kfifo 字符设备驱动源码，适合单 C 文件分析演示。
- `intrusive_list.h`：侵入式双向链表头文件，测试单头文件上传。
- `kfifo_project/`：事件队列工程，包含头文件、两个 C 文件和 Makefile；故意保留空队列读取、已删除链表节点转换两个经典缺陷。
- `kfifo_project.zip`：上述工程的可直接上传压缩包。

`binary/` 内是二进制类型的上传案例：

- `cache_irq.o`：课程 Cache 实验的真实 `.o` 目标文件。
- `miniEuler_lab8.elf`：miniEuler lab8 的真实 ELF 构建产物。
- `queue_driver.ko`：由 C 源编译的二进制上传夹具，扩展名用于覆盖 `.ko` 上传分支；它不是可装载的 Linux 内核模块，不能用于 `insmod`。

系统对二进制上传只做类型识别、大小限制和报告记录，不会加载或运行它们。
