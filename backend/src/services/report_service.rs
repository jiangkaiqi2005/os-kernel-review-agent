use crate::{config::Config, models::response::Report};
// Storage boundary: replace with a SQLite repository in a future version.
pub async fn save(config: &Config, report: &Report) -> Result<(), String> {
    let folder = config.root.join("reports");
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|_| "无法创建报告目录")?;
    let data = serde_json::to_vec_pretty(report).map_err(|_| "报告序列化失败")?;
    let temp = folder.join(format!("{}.tmp", uuid::Uuid::new_v4()));
    tokio::fs::write(&temp, data)
        .await
        .map_err(|_| "报告写入失败")?;
    tokio::fs::rename(temp, folder.join(format!("{}.json", report.task_id)))
        .await
        .map_err(|_| "报告写入失败".into())
}
pub async fn list(config: &Config) -> Result<Vec<Report>, String> {
    let folder = config.root.join("reports");
    let mut entries = match tokio::fs::read_dir(&folder).await {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };
    let mut reports: Vec<Report> = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        if entry.path().extension().is_none_or(|e| e != "json") {
            continue;
        }
        if let Ok(data) = tokio::fs::read(entry.path()).await {
            if let Ok(report) = serde_json::from_slice(&data) {
                reports.push(report);
            }
        }
    }
    reports.sort_by_key(|report| std::cmp::Reverse(report.created_at));
    reports.truncate(30);
    Ok(reports)
}
