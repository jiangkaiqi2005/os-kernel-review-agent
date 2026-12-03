# 可上传的真实格式样例

将本目录中的任一文件单独上传到评测工作台：

| 文件 | 类型 | 可检查内容 |
| --- | --- | --- |
| `demo.c` | C 源码 | Clang 静态检查；AI 评分需 DeepSeek 余额 |
| `demo.h` | C 头文件 | 单文件静态检查；AI 评分需 DeepSeek 余额 |
| `demo_project.zip` | C/H 工程包 | 解压、识别、静态检查；AI 评分需 DeepSeek 余额 |
| `demo.o` | AArch64 ELF 目标文件 | ELF 头、节和符号；没有源码评分 |
| `demo.ko` | 带 `.modinfo` 的 AArch64 ELF 可重定位文件 | ELF 结构检查；**仅作格式测试，不能加载进 Linux 内核** |
| `miniEuler_lab8.elf` | AArch64 ELF 可执行文件 | ELF 头、节和符号；没有源码评分 |

单独上传二进制文件时，工作台会保存结构检查结果，但不会反编译出源码或给出源码分数。要体验完整评测，请上传 `demo_project.zip`。本目录的二进制样例均含真正的 ELF 文件头；不像 `examples/binary_samples/` 中标注为 `FORMAT-TEST` 的占位文件。
