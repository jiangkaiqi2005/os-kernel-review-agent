mod config;
mod models;
mod routes;
mod services;
use axum::{
    extract::DefaultBodyLimit,
    routing::{get, post},
    Router,
};
use std::sync::Arc;
use tower_http::services::ServeDir;
#[derive(Clone)]
pub struct AppState {
    retry_lock: Arc<tokio::sync::Mutex<()>>,
    config: config::Config,
    slots: Arc<tokio::sync::Semaphore>,
    tasks: services::task_service::TaskStore,
}
fn app(config: config::Config) -> Router {
    let frontend = config.root.join("frontend");
    Router::new()
        .route(
            "/api/health",
            get(|| async { axum::Json(serde_json::json!({"status":"ok"})) }),
        )
        .route("/api/analyze", post(routes::analyze::analyze))
        .route("/api/tasks", post(routes::analyze::submit))
        .route("/api/tasks/{id}/retry", post(routes::analyze::retry))
        .route("/api/tasks/{id}", get(routes::analyze::task))
        .route("/api/reports/{id}", get(routes::analyze::saved_report))
        .route("/api/reports", get(routes::analyze::history))
        .layer(DefaultBodyLimit::max(
            services::file_service::MAX_UPLOAD_SIZE + 16 * 1024,
        ))
        .fallback_service(ServeDir::new(frontend))
        .with_state(AppState {
            retry_lock: Default::default(),
            config,
            slots: Arc::new(tokio::sync::Semaphore::new(2)),
            tasks: Default::default(),
        })
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = config::Config::load();
    println!("DEEPSEEK_API_KEY loaded: {}", config.api_key.is_some());
    if !services::clang_service::available(&config).await {
        eprintln!("未检测到可用 Clang，请安装 LLVM 或设置 CLANG_PATH；网页仍可启动。");
    }
    if config.api_key.is_none() {
        eprintln!("{}", services::llm_service::NO_KEY);
    }
    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let port: u16 = std::env::var("PORT")
        .unwrap_or_else(|_| "3000".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind((host.as_str(), port)).await?;
    println!(
        "操作系统内核代码评测智能体：http://{}",
        listener.local_addr()?
    );
    axum::serve(listener, app(config))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    #[tokio::test]
    async fn health_and_frontend() {
        for path in ["/api/health", "/", "/app.js", "/style.css"] {
            let response = app(config::Config::load())
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), 200, "{path}");
        }
    }
    #[tokio::test]
    async fn rejects_invalid_multipart() {
        let response = app(config::Config::load())
            .oneshot(Request::post("/api/analyze").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 400);
    }

    #[tokio::test]
    async fn asynchronous_task_retains_report_and_finishes_failed_archives() {
        use http_body_util::BodyExt;
        let mut config = config::Config::load();
        config.api_key = None; // Tests must never send source to an external AI service.
        let root = std::env::temp_dir().join(format!("kernel-api-test-{}", uuid::Uuid::new_v4()));
        config.root = root.clone();
        let router = app(config);
        for (filename, source, expected) in [
            ("good.c", "int value(void) { return 1; }", "partial"),
            ("bad.zip", "not a zip", "failed"),
        ] {
            let body = format!("--boundary\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n{source}\r\n--boundary--\r\n");
            let response = router
                .clone()
                .oneshot(
                    Request::post("/api/tasks")
                        .header("content-type", "multipart/form-data; boundary=boundary")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), 202);
            let submitted: serde_json::Value =
                serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes())
                    .unwrap();
            let id = submitted["task_id"].as_str().unwrap();
            let mut task = serde_json::Value::Null;
            for _ in 0..500 {
                let response = router
                    .clone()
                    .oneshot(
                        Request::get(format!("/api/tasks/{id}"))
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), 200);
                task = serde_json::from_slice(
                    &response.into_body().collect().await.unwrap().to_bytes(),
                )
                .unwrap();
                if task["status"] != "running" {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert_eq!(task["status"], expected, "{task}");
            assert!(!task["stages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["status"] == "running" || s["status"] == "pending"));
            if expected == "partial" {
                let response = router
                    .clone()
                    .oneshot(
                        Request::get(task["report_url"].as_str().unwrap())
                            .body(Body::empty())
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), 200);
                let report: serde_json::Value = serde_json::from_slice(
                    &response.into_body().collect().await.unwrap().to_bytes(),
                )
                .unwrap();
                assert_eq!(report["coverage"]["static_checked"], 1);
                assert!(report["message"].as_str().unwrap().contains("Key 未配置"));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
