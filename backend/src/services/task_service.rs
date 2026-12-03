use crate::models::response::Step;
use serde::Serialize;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::RwLock;

pub type TaskStore = Arc<RwLock<HashMap<String, Task>>>;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub task_id: String,
    pub filename: String,
    pub status: String,
    pub stage: String,
    pub message: String,
    pub started_at: u64,
    pub updated_at: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub current_file: Option<String>,
    pub stages: Vec<Step>,
    pub preview: serde_json::Value,
    pub report_url: Option<String>,
}

#[derive(Clone)]
pub struct Progress {
    pub store: TaskStore,
    pub id: String,
}

impl Progress {
    pub async fn update(&self, stage: &str, status: &str, message: impl Into<String>) {
        let mut tasks = self.store.write().await;
        if let Some(task) = tasks.get_mut(&self.id) {
            let message = message.into();
            task.stage = stage.into();
            task.message = message.clone();
            task.updated_at = now();
            if let Some(step) = task.stages.iter_mut().find(|s| s.name == stage) {
                step.status = status.into();
                step.message = message;
            }
        }
    }

    pub async fn preview(&self, values: serde_json::Value) {
        if let Some(t) = self.store.write().await.get_mut(&self.id) {
            for (k, v) in values.as_object().unwrap() {
                t.preview[k] = v.clone();
            }
        }
    }

    pub async fn files(&self, done: usize, total: usize, current: Option<String>) {
        if let Some(task) = self.store.write().await.get_mut(&self.id) {
            task.files_done = done;
            task.files_total = total;
            task.current_file = current;
            task.updated_at = now();
        }
    }

    pub async fn finish(&self, status: &str, message: impl Into<String>, saved: bool) {
        if let Some(task) = self.store.write().await.get_mut(&self.id) {
            task.status = status.into();
            task.message = message.into();
            task.current_file = None;
            task.updated_at = now();
            task.report_url = saved.then(|| format!("/api/reports/{}", self.id));
            for step in &mut task.stages {
                if step.status == "running" {
                    step.status = if status == "failed" {
                        "failed"
                    } else {
                        "completed"
                    }
                    .into();
                } else if step.status == "pending" {
                    step.status = "skipped".into();
                    step.message = "任务提前结束，未执行此阶段".into();
                }
            }
        }
    }
}

pub async fn create(store: &TaskStore, id: &str, filename: &str) -> Progress {
    let mut tasks = store.write().await;
    // Bound retained metadata; reports themselves live on disk, not in the task map.
    if tasks.len() >= 64 {
        let oldest = tasks
            .values()
            .filter(|t| t.status != "running")
            .min_by_key(|t| t.started_at)
            .map(|t| t.task_id.clone());
        if let Some(id) = oldest {
            tasks.remove(&id);
        }
    }
    let stages = [
        ("extract", "解压与校验"),
        ("inspect", "工程识别"),
        ("build", "隔离构建"),
        ("static", "逐文件静态分析"),
        ("kernel", "内核专项检查"),
        ("ai", "AI 综合评测"),
        ("verify", "跨文件复核"),
        ("score", "五维评分"),
        ("report", "保存报告"),
    ]
    .into_iter()
    .map(|(name, label)| Step::new(name, "pending", label))
    .collect();
    tasks.insert(
        id.into(),
        Task {
            task_id: id.into(),
            filename: filename.into(),
            status: "running".into(),
            stage: "extract".into(),
            message: "文件已接收，准备解压".into(),
            started_at: now(),
            updated_at: now(),
            files_done: 0,
            files_total: 0,
            current_file: None,
            stages,
            preview: serde_json::Value::Null,
            report_url: None,
        },
    );
    Progress {
        store: store.clone(),
        id: id.into(),
    }
}
