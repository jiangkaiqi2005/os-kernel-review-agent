use crate::{
    config::Config,
    models::response::{BuildContext, ClangResult},
};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

const OUTPUT_LIMIT: u64 = 256 * 1024;
async fn capped(reader: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(OUTPUT_LIMIT).read_to_end(&mut bytes).await?;
    Ok(bytes)
}
pub async fn available(config: &Config) -> bool {
    matches!(tokio::time::timeout(Duration::from_secs(5), Command::new(&config.clang).arg("--version").kill_on_drop(true).output()).await, Ok(Ok(out)) if out.status.success())
}
async fn run(
    config: &Config,
    path: &Path,
    project_root: &Path,
    context: &BuildContext,
    format: &str,
) -> Result<ClangResult, String> {
    let mut cmd = Command::new(&config.clang);
    cmd.args([
        "--analyze",
        "-x",
        "c",
        "-std=c11",
        "-nostdinc",
        "-fno-color-diagnostics",
        "-ferror-limit=10",
        "-Wno-everything",
        "-Xclang",
        "-analyzer-output",
    ])
    .arg("-Xclang")
    .arg(format)
    .arg("-I")
    .arg(config.root.join("backend/include"))
    .arg("-I")
    .arg(project_root)
    .arg("-I")
    .arg(project_root.join("include"))
    .arg("-I")
    .arg(path.parent().ok_or("上传文件路径无父目录")?)
    .args(["-o", "-"]);
    for dir in &context.include_dirs {
        cmd.arg("-I").arg(project_root.join(dir));
    }
    // Course archives contain separate labs. Resolve each unit's own include/bsp
    // directories before considering another lab's headers.
    let mut parent = path.parent();
    while let Some(dir) = parent {
        if !dir.starts_with(project_root) {
            break;
        }
        for name in ["include", "bsp"] {
            let candidate = dir.join(name);
            if candidate.is_dir() {
                cmd.arg("-I").arg(candidate);
            }
        }
        parent = dir.parent();
    }
    if context
        .toolchain_hints
        .iter()
        .any(|s| s.contains("aarch64"))
    {
        cmd.arg("--target=aarch64-none-elf");
    }
    for define in &context.defines {
        cmd.arg(format!("-D{define}"));
    }
    cmd.arg(path)
        // CreateProcess on Windows rejects long working directories even when LLVM
        // itself can read the source path. Use the short per-task project root.
        .current_dir(project_root)
        .env_remove("CPATH")
        .env_remove("C_INCLUDE_PATH")
        .env_remove("CPLUS_INCLUDE_PATH")
        .env_remove("DEEPSEEK_API_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 Clang：{e}；请检查 LLVM 路径与工程目录。"))?;
    let stdout = child.stdout.take().ok_or("无法读取 Clang 标准输出")?;
    let stderr = child.stderr.take().ok_or("无法读取 Clang 错误输出")?;
    let operation = async {
        let (status, out, err) = tokio::try_join!(child.wait(), capped(stdout), capped(stderr))?;
        Ok::<_, std::io::Error>((status, out, err))
    };
    let (status, out, err) = match tokio::time::timeout(Duration::from_secs(20), operation).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => {
            let _ = child.kill().await;
            return Err("读取 Clang 输出失败".into());
        }
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("Clang 分析超过 20 秒，已终止".into());
        }
    };
    if out.len() >= OUTPUT_LIMIT as usize || err.len() >= OUTPUT_LIMIT as usize {
        return Err("Clang 输出超过安全限制，请缩小源码".into());
    }
    let stdout = String::from_utf8_lossy(&out).into_owned();
    let stderr = String::from_utf8_lossy(&err).into_owned();
    let sarif: Option<serde_json::Value> = if format == "sarif" {
        serde_json::from_str(&stdout).ok()
    } else {
        None
    };
    let issue_count = sarif
        .as_ref()
        .and_then(|v| v["runs"].as_array())
        .map(|runs| {
            runs.iter()
                .map(|r| r["results"].as_array().map_or(0, Vec::len))
                .sum()
        })
        .unwrap_or_else(|| stderr.lines().filter(|l| l.contains("warning:")).count());
    Ok(ClangResult {
        success: status.success(),
        stdout,
        stderr,
        issue_count,
        exit_code: status.code(),
        format: if sarif.is_some() { "sarif" } else { "text" }.into(),
        sarif,
    })
}
pub async fn analyze(
    config: &Config,
    path: &Path,
    project_root: &Path,
    context: &BuildContext,
) -> Result<ClangResult, String> {
    let result = run(config, path, project_root, context, "sarif").await?;
    if result.stderr.contains("invalid value 'sarif'")
        || result.stderr.contains("unknown argument")
        || (result.success && result.sarif.is_none())
    {
        run(config, path, project_root, context, "text").await
    } else {
        Ok(result)
    }
}
