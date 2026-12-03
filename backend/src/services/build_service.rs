use crate::models::response::{BuildDiagnostic, BuildResult};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::process::Command;

// A build is intentionally disabled unless the deployment supplies an isolated runner.
// The runner receives only the project directory and must provide network/CPU/memory/process limits.
pub async fn build(root: &Path, has_makefile: bool) -> BuildResult {
    if !has_makefile {
        return BuildResult {
            attempted: false,
            success: None,
            command: None,
            stdout: String::new(),
            stderr: String::new(),
            artifacts: Vec::new(),
            diagnostics: Vec::new(),
            reason: "未检测到支持的构建配置；已跳过真实编译，仍继续静态分析。".into(),
        };
    }
    let runner=match std::env::var("PROJECT_BUILD_RUNNER"){Ok(v) if !v.trim().is_empty()=>v,_=>return BuildResult{attempted:false,success:None,command:None,stdout:String::new(),stderr:String::new(),artifacts:Vec::new(),diagnostics:Vec::new(),reason:"未配置隔离构建运行器，已跳过真实编译；源码与已有编译产物仍会评测。CMake/交叉编译工程还需要对应工具链。".into()}};
    let mut cmd = Command::new(&runner);
    cmd.current_dir(root)
        .arg(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env_clear();
    // The runner itself is deployment-owned. It needs PATH/SystemRoot to invoke
    // Docker or its sandbox binary; user-controlled project environment stays cleared.
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    match tokio::time::timeout(Duration::from_secs(45), cmd.output()).await {
        Ok(Ok(out)) => BuildResult {
            attempted: true,
            success: Some(out.status.success()),
            command: Some(runner),
            stdout: String::from_utf8_lossy(&out.stdout)
                .chars()
                .take(128 * 1024)
                .collect(),
            stderr: String::from_utf8_lossy(&out.stderr)
                .chars()
                .take(128 * 1024)
                .collect(),
            artifacts: artifacts(root),
            diagnostics: parse_diagnostics(&out.stdout, &out.stderr),
            reason: if out.status.success() {
                "隔离构建完成".into()
            } else {
                "隔离构建失败；完整受限日志见下方".into()
            },
        },
        Ok(Err(_)) => BuildResult {
            attempted: true,
            success: None,
            command: Some(runner),
            stdout: String::new(),
            stderr: String::new(),
            artifacts: Vec::new(),
            diagnostics: Vec::new(),
            reason: "无法启动隔离构建运行器".into(),
        },
        Err(_) => BuildResult {
            attempted: true,
            success: None,
            command: Some(runner),
            stdout: String::new(),
            stderr: String::new(),
            artifacts: Vec::new(),
            diagnostics: Vec::new(),
            reason: "构建超过 45 秒限制，已终止".into(),
        },
    }
}
fn parse_diagnostics(stdout: &[u8], stderr: &[u8]) -> Vec<BuildDiagnostic> {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let re =
        regex::Regex::new(r"(?m)^(.+?):(\d+)(?::\d+)?:\s*(warning|error|fatal error):\s*(.+)$")
            .expect("literal regex");
    re.captures_iter(&text)
        .take(200)
        .map(|c| BuildDiagnostic {
            file: Some(c[1].replace('\\', "/")),
            line: c[2].parse().ok(),
            level: c[3].to_string(),
            message: c[4].trim().to_string(),
        })
        .collect()
}
fn artifacts(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path)
                } else if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("o" | "ko" | "elf")
                ) {
                    if let Ok(rel) = path.strip_prefix(root) {
                        out.push(rel.to_string_lossy().replace('\\', "/"))
                    }
                }
            }
        }
    }
    out.sort();
    out.into_iter().take(100).collect()
}
