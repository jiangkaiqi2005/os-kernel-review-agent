use crate::{
    models::response::{ClangResult, Coverage, FileDiagnostic, Report, Step},
    services::{
        build_service, clang_service, file_service, kernel_service, project_service,
        report_service,
        task_service::{self, Progress, Task},
    },
    AppState,
};
use axum::{
    extract::{Multipart, Path, State},
    http::StatusCode,
    Json,
};
use std::path::{Path as FsPath, PathBuf};

type ApiError = (StatusCode, Json<serde_json::Value>);
fn error(status: StatusCode, message: impl Into<String>) -> ApiError {
    (
        status,
        Json(serde_json::json!({"status":"error", "message":message.into()})),
    )
}
fn bad(message: impl Into<String>) -> ApiError {
    error(StatusCode::BAD_REQUEST, message)
}

struct Upload {
    filename: String,
    input: PathBuf,
}
async fn read_upload(
    state: &AppState,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Result<Upload, ApiError> {
    use tokio::io::AsyncWriteExt;
    let mut multipart = multipart.map_err(|_| bad("请使用 multipart/form-data 上传 file 字段"))?;
    let mut upload = None;
    while let Some(mut field) = multipart
        .next_field()
        .await
        .map_err(|_| bad("上传请求不合法或超过 512 MiB 限制"))?
    {
        if upload.is_some() || field.name() != Some("file") {
            return Err(bad("仅允许上传一个名为 file 的文件字段"));
        }
        let filename = field
            .file_name()
            .ok_or_else(|| bad("缺少文件名"))?
            .to_owned();
        file_service::validate_upload_size(&filename, 1).map_err(bad)?;
        let folder = state
            .config
            .root
            .join("uploads")
            .join(uuid::Uuid::new_v4().to_string());
        tokio::fs::create_dir_all(&folder)
            .await
            .map_err(|_| bad("无法创建上传目录"))?;
        let input = folder.join("input.upload");
        let mut output = tokio::fs::File::create(&input)
            .await
            .map_err(|_| bad("无法写入上传文件"))?;
        let mut size = 0usize;
        while let Some(chunk) = field
            .chunk()
            .await
            .map_err(|_| bad("读取上传数据失败或文件超过 512 MiB"))?
        {
            size = size
                .checked_add(chunk.len())
                .ok_or_else(|| bad("上传大小溢出"))?;
            if size > file_service::MAX_UPLOAD_SIZE {
                return Err(bad("上传文件超过 512 MiB"));
            }
            output
                .write_all(&chunk)
                .await
                .map_err(|_| bad("保存上传文件失败"))?;
        }
        output.flush().await.map_err(|_| bad("保存上传文件失败"))?;
        file_service::validate_upload_size(&filename, size).map_err(bad)?;
        upload = Some(Upload { filename, input });
    }
    upload.ok_or_else(|| bad("请选择源码、工程 ZIP 或受支持的编译产物"))
}

// Compatibility endpoint for existing scripts. New UI uses asynchronous tasks.
pub async fn analyze(
    State(state): State<AppState>,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Result<Json<Report>, ApiError> {
    let _permit = state.slots.clone().try_acquire_owned().map_err(|_| {
        error(
            StatusCode::TOO_MANY_REQUESTS,
            "当前分析任务已满，请稍后重试",
        )
    })?;
    let Upload { filename, input } = read_upload(&state, multipart).await?;
    let id = uuid::Uuid::new_v4().to_string();
    let progress = task_service::create(&state.tasks, &id, &filename).await;
    let result = execute(state, id, filename, input, Some(progress.clone())).await;
    match &result {
        Ok(r) => progress.finish(&r.status, "报告已保存", true).await,
        Err(e) => progress.finish("failed", e, false).await,
    }
    result.map(Json).map_err(bad)
}

pub async fn submit(
    State(state): State<AppState>,
    multipart: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let permit = state.slots.clone().try_acquire_owned().map_err(|_| {
        error(
            StatusCode::TOO_MANY_REQUESTS,
            "当前分析任务已满，请稍后重试",
        )
    })?;
    let Upload { filename, input } = read_upload(&state, multipart).await?;
    let id = uuid::Uuid::new_v4().to_string();
    let progress = task_service::create(&state.tasks, &id, &filename).await;
    let task_id = id.clone();
    tokio::spawn(async move {
        let reporter = progress.clone();
        // Supervise panics too, so the UI never waits forever.
        let job = tokio::spawn(async move {
            let _permit = permit;
            execute(state, task_id, filename, input, Some(progress)).await
        })
        .await;
        match job {
            Ok(Ok(report)) => {
                reporter
                    .finish(
                        &report.status,
                        report.message.as_deref().unwrap_or("全部评测阶段已结束"),
                        true,
                    )
                    .await
            }
            Ok(Err(message)) => reporter.finish("failed", message, false).await,
            Err(_) => {
                reporter
                    .finish(
                        "failed",
                        "服务端任务意外中断，请重新提交；已有历史记录仍保留。",
                        false,
                    )
                    .await
            }
        }
    });
    Ok((
        StatusCode::ACCEPTED,
        Json(
            serde_json::json!({"task_id":id, "status":"running", "status_url":format!("/api/tasks/{id}")}),
        ),
    ))
}

pub async fn task(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Task>, ApiError> {
    state
        .tasks
        .read()
        .await
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or_else(|| {
            error(
                StatusCode::NOT_FOUND,
                "任务不存在或服务已重启，请查看历史报告或重新提交。",
            )
        })
}

pub async fn saved_report(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Report>, ApiError> {
    if uuid::Uuid::parse_str(&id).is_err() {
        return Err(bad("任务编号格式错误"));
    }
    let bytes = tokio::fs::read(state.config.root.join("reports").join(format!("{id}.json")))
        .await
        .map_err(|_| error(StatusCode::NOT_FOUND, "报告尚未生成或不存在"))?;
    serde_json::from_slice(&bytes)
        .map(Json)
        .map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "报告读取失败"))
}

async fn update(
    progress: &Option<Progress>,
    phase: &str,
    status: &str,
    message: impl Into<String>,
) {
    if let Some(progress) = progress {
        progress.update(phase, status, message).await;
    }
}

async fn execute(
    state: AppState,
    task_id: String,
    filename: String,
    input: PathBuf,
    progress: Option<Progress>,
) -> Result<Report, String> {
    update(
        &progress,
        "extract",
        "running",
        "正在校验并递归展开 ZIP，忽略 macOS 附带文件",
    )
    .await;
    let folder = state.config.root.join("uploads").join(&task_id);
    let unpacked = project_service::unpack_from_path(&filename, &input, &folder).await?;

    let root = unpacked.root;
    update(&progress, "extract", "completed", &unpacked.note).await;
    update(
        &progress,
        "inspect",
        "running",
        "正在识别源码、CMake/Makefile 和编译产物",
    )
    .await;
    let inspect_root = root.clone();
    let display = filename.clone();
    let (mut project, sources, binary_inspection) =
        tokio::task::spawn_blocking(move || project_service::inspect(&inspect_root, &display))
            .await
            .map_err(|_| "工程识别任务中断")??;
    project.extraction_note = Some(unpacked.note.clone());
    project.excluded_files = unpacked.excluded;
    if let Some(p) = &progress {
        p.preview(serde_json::json!({"project":project.project_type,"ai_total":project.files.iter().filter(|f|crate::services::inspection::is_source(f)).count(),"structure":project.files})).await;
    }
    let mut steps = vec![
        Step::new("project_intake", "completed", unpacked.note),
        Step::new(
            "project_inspect",
            "completed",
            format!(
                "{}，识别 {} 个 C/H 文件、{} 个编译产物",
                project.project_type,
                sources.len(),
                binary_inspection.len()
            ),
        ),
    ];
    update(
        &progress,
        "inspect",
        "completed",
        &steps.last().unwrap().message,
    )
    .await;
    update(&progress, "build", "running", "检查隔离构建环境").await;
    let build = build_service::build(&root, !project.build_files.is_empty()).await;
    let build_status = if !build.attempted {
        "skipped"
    } else if build.success == Some(true) {
        "completed"
    } else {
        "failed"
    };
    update(&progress, "build", build_status, &build.reason).await;
    steps.push(Step::new(
        "isolated_build",
        build_status,
        build.reason.clone(),
    ));

    // Headers participate through C translation units; standalone H uploads are checked directly.
    let c_files: Vec<_> = sources
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("c")))
        .cloned()
        .collect();
    let static_files = if c_files.is_empty() {
        sources.clone()
    } else {
        c_files
    };
    let mut coverage = Coverage {
        source_files: sources.len(),
        static_total: static_files.len(),
        ..Coverage::default()
    };
    let limit = static_files.len().min(200);
    let mut diagnostics = Vec::new();
    update(
        &progress,
        "static",
        if limit == 0 { "skipped" } else { "running" },
        if limit == 0 {
            "未发现可分析的 C/H 文件"
        } else {
            "逐个检查 C 文件；头文件通过包含关系参与分析"
        },
    )
    .await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(180);
    for (index, path) in static_files.iter().take(limit).enumerate() {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        let file = relative(&root, path);
        if let Some(p) = &progress {
            p.files(index, static_files.len(), Some(file.clone())).await;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let clang = match tokio::time::timeout(
            remaining,
            clang_service::analyze(&state.config, path, &root, &project.build_context),
        )
        .await
        {
            Ok(Ok(clang)) => clang,
            Ok(Err(message)) => failed_clang(message),
            Err(_) => failed_clang("工程静态分析已达到 180 秒预算，保留已完成结果。".into()),
        };
        coverage.static_checked += 1;
        if !clang.success {
            coverage.static_failed += 1;
        }
        if let Some(p) = &progress {
            p.preview(serde_json::json!({"diagnostics":diagnostics.iter().map(|d:&FileDiagnostic| (&d.file,d.clang.issue_count,d.clang.success)).chain(std::iter::once((&file,clang.issue_count,clang.success))).collect::<Vec<_>>(), "latest_diagnostic": {"file":file, "text":clang.stderr.chars().take(1600).collect::<String>()}})).await;
        }
        diagnostics.push(FileDiagnostic { file, clang });
        if let Some(p) = &progress {
            p.files(index + 1, static_files.len(), None).await;
        }
    }
    coverage.static_skipped = static_files.len().saturating_sub(coverage.static_checked);
    let static_note = format!("已检查 {}/{} 个 C/H 分析单元；{} 个因语法、平台上下文或工具问题未完成，{} 个因数量/时间限制跳过。", coverage.static_checked, coverage.static_total, coverage.static_failed, coverage.static_skipped);
    let static_status = if coverage.static_total == 0 {
        "skipped"
    } else if coverage.static_failed > 0 || coverage.static_skipped > 0 {
        "failed"
    } else {
        "completed"
    };
    update(&progress, "static", static_status, &static_note).await;
    steps.push(Step::new(
        "multi_file_static_analysis",
        static_status,
        static_note,
    ));
    let primary = diagnostics.first().map(|d| {
        let mut combined = d.clang.clone();
        combined.issue_count = diagnostics.iter().map(|d| d.clang.issue_count).sum();
        combined.success = coverage.static_failed == 0 && coverage.static_skipped == 0;
        combined
    });
    update(
        &progress,
        "kernel",
        "running",
        "检查内核资源生命周期、同步和接口使用",
    )
    .await;
    let kernel_root = root.clone();
    let kernel_sources = sources.clone();
    let kernel_findings =
        tokio::task::spawn_blocking(move || kernel_service::analyze(&kernel_root, &kernel_sources))
            .await
            .map_err(|_| "内核检查任务中断")?;
    let kernel_note = format!(
        "检查 {} 个 C/H 文件，发现 {} 项规则线索（需要结合上下文确认）",
        sources.len(),
        kernel_findings.len()
    );
    let kernel_status = if sources.is_empty() {
        "skipped"
    } else {
        "completed"
    };
    update(&progress, "kernel", kernel_status, &kernel_note).await;
    steps.push(Step::new("kernel_checks", kernel_status, kernel_note));

    let inspection = crate::services::inspection::Inspection::new(&root, &project.files);
    let mut report = Report {
        task_id,
        filename,
        status: "partial".into(),
        inspection: Some(inspection),
        created_at: task_service::now(),
        agent_steps: steps,
        project,
        binary_inspection,
        kernel_findings,
        build,
        clang: primary,
        file_diagnostics: diagnostics,
        review: None,
        message: None,
        coverage,
    };
    if sources.is_empty() {
        let (status, message) = binary_only_result(&report.binary_inspection);
        report.status = status.into();
        report.message = Some(message.into());
        report.agent_steps.push(Step::new(
            "binary_structure",
            if status == "unsupported" {
                "failed"
            } else {
                "completed"
            },
            message,
        ));
        report.agent_steps.push(Step::new(
            "ai",
            "skipped",
            "没有源码，未执行 AI 源码分析与五维评分",
        ));
        update(&progress, "ai", "skipped", "没有源码，已跳过 AI 源码分析").await;
        update(&progress, "verify", "skipped", "没有源码，无需跨文件复核").await;
        update(
            &progress,
            "score",
            "skipped",
            "只有编译产物，不生成源码评分",
        )
        .await;
        report_service::save(&state.config, &report).await?;
        update(&progress, "report", "completed", "结构检查报告已保存").await;
        return Ok(report);
    }
    crate::services::inspection::run(&state.config, &mut report, &root, progress.as_ref(), None)
        .await?;
    report_service::save(&state.config, &report).await?;
    update(
        &progress,
        "report",
        "completed",
        "报告已保存，可在历史记录中查看",
    )
    .await;
    Ok(report)
}

fn binary_only_result(
    binaries: &[crate::models::response::BinaryInfo],
) -> (&'static str, &'static str) {
    if binaries.iter().any(|b| b.format != "未知二进制格式") {
        (
            "partial",
            "已完成编译产物结构检查；未提供源码，不进行 Clang 源码分析或五维评分",
        )
    } else if binaries.is_empty() {
        ("unsupported", "未发现可分析的源码或受支持的编译产物")
    } else {
        (
            "unsupported",
            "文件扩展名受支持，但内容不是可识别的 ELF/COFF 编译产物；无法进行结构检查或源码评分",
        )
    }
}

#[cfg(test)]
mod binary_only_tests {
    use super::binary_only_result;
    use crate::models::response::BinaryInfo;

    fn binary(format: &str) -> BinaryInfo {
        BinaryInfo {
            file: "sample.elf".into(),
            format: format.into(),
            architecture: None,
            bits: None,
            symbol_count: None,
            section_names: vec![],
            symbol_preview: vec![],
            undefined_symbols: vec![],
            note: String::new(),
        }
    }

    #[test]
    fn valid_binary_keeps_structure_result_without_source_score() {
        let (status, message) = binary_only_result(&[binary("ELF")]);
        assert_eq!(status, "partial");
        assert!(message.contains("结构检查"));
        assert!(message.contains("不进行 Clang"));
    }

    #[test]
    fn renamed_non_binary_is_unsupported() {
        let (status, message) = binary_only_result(&[binary("未知二进制格式")]);
        assert_eq!(status, "unsupported");
        assert!(message.contains("不是可识别的 ELF/COFF"));
    }
}

fn failed_clang(message: String) -> ClangResult {
    ClangResult {
        success: false,
        stdout: String::new(),
        stderr: message,
        issue_count: 0,
        exit_code: None,
        format: "text".into(),
        sarif: None,
    }
}
fn relative(root: &FsPath, path: &FsPath) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
pub async fn history(State(state): State<AppState>) -> Json<Vec<Report>> {
    Json(
        report_service::list(&state.config)
            .await
            .unwrap_or_default(),
    )
}

#[derive(serde::Deserialize)]
pub struct Retry {
    file: Option<String>,
}
pub async fn retry(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(request): Json<Retry>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    let guard = state.retry_lock.lock().await;
    if state
        .tasks
        .read()
        .await
        .get(&id)
        .is_some_and(|t| t.status == "running")
    {
        return Err(error(StatusCode::CONFLICT, "该任务正在执行"));
    }
    let Json(mut report) = saved_report(State(state.clone()), Path(id.clone())).await?;
    if !report
        .inspection
        .as_ref()
        .is_some_and(|i| i.retryable(request.file.as_deref()))
    {
        return Err(bad("该报告或文件没有可重试的检查"));
    }
    let permit = state
        .slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| error(StatusCode::TOO_MANY_REQUESTS, "当前任务已满"))?;
    let progress = task_service::create(&state.tasks, &id, &report.filename).await;
    drop(guard);
    let root = state.config.root.join("uploads").join(&id).join("project");
    let reporter = progress.clone();
    tokio::spawn(async move {
        let result = tokio::spawn(async move {
            let _permit = permit;
            progress
                .files(
                    report.coverage.static_checked,
                    report.coverage.static_total,
                    None,
                )
                .await;
            crate::services::inspection::run(
                &state.config,
                &mut report,
                &root,
                Some(&progress),
                request.file.as_deref(),
            )
            .await?;
            Ok::<_, String>(report)
        })
        .await;
        match result {
            Ok(Ok(r)) => {
                reporter
                    .finish(&r.status, r.message.unwrap_or_default(), true)
                    .await
            }
            _ => {
                reporter
                    .finish("failed", "重试中断，已有结果已保留", true)
                    .await
            }
        }
    });
    Ok((
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"task_id":id})),
    ))
}
