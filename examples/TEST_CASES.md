# 上传测试案例

优先使用 `classic_cases/` 中的案例。它们覆盖前端允许上传的全部六种类型，并且对应操作系统课程中常见的内核/驱动代码场景。

| 类型 | 推荐上传文件 | 经典场景 | 预期现象 |
| --- | --- | --- | --- |
| `.c` | `classic_cases/classic_null_deref.c` | 内核风格的 `kmalloc` 后未检查返回值 | 识别为单个 C 源文件；静态分析应给出空指针解引用或风险提示。 |
| `.c` | `classic_cases/linux_kfifo_chardev.c` | Linux 字符设备与 kfifo 驱动实现 | 用于验证较完整的内核模块源文件展示、API 识别和报告生成。 |
| `.h` | `classic_cases/intrusive_list.h` | 侵入式双向链表 | 识别为头文件；可观察独立头文件的静态检查与源码展示。 |
| `.zip` | `classic_cases/kfifo_project.zip` | 多文件事件队列/驱动模拟工程 | 自动解压并识别 Makefile、2 个 C 文件和 1 个头文件；报告应列出工程结构及多文件诊断。 |
| `.o` | `classic_cases/binary/cache_irq.o` | Cache 实验中的真实中断目标文件 | 识别为编译产物工程，展示二进制文件基本信息。 |
| `.ko` | `classic_cases/binary/queue_driver.ko` | 内核模块上传路径夹具 | 触发 `.ko` 工程识别分支；此文件是编译后的二进制夹具，**不是可加载的 Linux 内核模块**。 |
| `.elf` | `classic_cases/binary/miniEuler_lab8.elf` | miniEuler lab8 的真实 ELF 镜像 | 识别为编译产物工程，展示 ELF 文件基本信息。 |

`cache_irq.o` 与 `miniEuler_lab8.elf` 均来自现有课程实验构建结果。`.ko` 案例特意只用于验证上传、识别和报告流程：当前系统不加载、执行或反汇编用户上传的二进制文件。

真实构建只会在配置 `PROJECT_BUILD_RUNNER` 的隔离环境中执行；未配置时，ZIP 工程仍会完成解压、工程识别和多文件静态分析。
