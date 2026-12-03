use crate::models::response::{KernelFinding, Severity};
use std::path::{Path, PathBuf};

// Deterministic, source-level kernel checks. These are deliberately reported
// separately from Clang and AI conclusions so their evidence is never confused.
pub fn analyze(root: &Path, sources: &[PathBuf]) -> Vec<KernelFinding> {
    let mut findings = Vec::new();
    for path in sources {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let file = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let lines: Vec<&str> = text.lines().collect();
        let mut spin_lock_line = None;
        let mut has_kref_get = false;
        let mut has_kref_put = false;
        let mut request_irq_line = None;
        for (index, line) in lines.iter().enumerate() {
            let n = index + 1;
            if line.contains("spin_lock") && !line.contains("spin_unlock") {
                spin_lock_line = Some(n);
            }
            if spin_lock_line.is_some()
                && (line.contains("copy_to_user")
                    || line.contains("copy_from_user")
                    || line.contains("mutex_lock")
                    || line.contains("msleep")
                    || line.contains("schedule("))
            {
                findings.push(KernelFinding {
                    file: file.clone(),
                    line: n,
                    rule: "sleep-under-spinlock".into(),
                    severity: Severity::High,
                    message: format!(
                        "第 {} 行附近持有自旋锁时调用了可能睡眠的接口",
                        spin_lock_line.unwrap_or(n)
                    ),
                    suggestion: "在调用可能睡眠的接口前释放自旋锁，或改用适合该上下文的同步方案。"
                        .into(),
                });
                spin_lock_line = None;
            }
            if line.contains("spin_unlock") {
                spin_lock_line = None;
            }
            if line.contains("kref_get(") {
                has_kref_get = true;
            }
            if line.contains("kref_put(") {
                has_kref_put = true;
            }
            if line.contains("request_irq(") {
                request_irq_line = Some(n);
            }
        }
        if has_kref_get && !has_kref_put {
            findings.push(KernelFinding {
                file: file.clone(),
                line: 1,
                rule: "kref-balance".into(),
                severity: Severity::Medium,
                message: "检测到 kref_get 但未检测到 kref_put，引用计数释放路径可能缺失。".into(),
                suggestion: "核对所有成功和错误返回路径，确保每次增加引用均有对应 kref_put。"
                    .into(),
            });
        }
        if let Some(line) = request_irq_line {
            if !text.contains("free_irq(") {
                findings.push(KernelFinding {
                    file: file.clone(),
                    line,
                    rule: "irq-release".into(),
                    severity: Severity::Medium,
                    message:
                        "检测到 request_irq 但未检测到 free_irq，卸载或失败路径可能泄漏中断资源。"
                            .into(),
                    suggestion: "在驱动 remove/exit 及后续初始化失败路径中调用 free_irq。".into(),
                });
            }
        }
    }
    findings
}
