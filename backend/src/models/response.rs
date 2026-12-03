use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub name: String,
    pub status: String,
    pub message: String,
}
impl Step {
    pub fn new(name: &str, status: &str, message: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            status: status.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClangResult {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
    pub issue_count: usize,
    pub exit_code: Option<i32>,
    pub format: String,
    pub sarif: Option<serde_json::Value>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileDiagnostic {
    pub file: String,
    pub clang: ClangResult,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub name: String,
    #[serde(default)]
    pub project_key: String,
    pub project_type: String,
    pub files: Vec<String>,
    pub source_files: usize,
    pub binary_files: Vec<String>,
    pub build_files: Vec<String>,
    #[serde(default)]
    pub config_files: Vec<String>,
    #[serde(default)]
    pub build_context: BuildContext,
    #[serde(default)]
    pub dependencies: DependencyInfo,
    pub extraction_note: Option<String>,
    #[serde(default)]
    pub excluded_files: Vec<ExcludedFile>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BuildContext {
    pub include_dirs: Vec<String>,
    pub defines: Vec<String>,
    pub toolchain_hints: Vec<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DependencyInfo {
    pub local_includes: Vec<String>,
    pub missing_local_includes: Vec<String>,
    pub external_headers: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BinaryInfo {
    pub file: String,
    pub format: String,
    pub architecture: Option<String>,
    pub bits: Option<u8>,
    pub symbol_count: Option<u64>,
    #[serde(default)]
    pub section_names: Vec<String>,
    #[serde(default)]
    pub symbol_preview: Vec<String>,
    #[serde(default)]
    pub undefined_symbols: Vec<String>,
    pub note: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct KernelFinding {
    pub file: String,
    pub line: usize,
    pub rule: String,
    pub severity: Severity,
    pub message: String,
    pub suggestion: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildResult {
    pub attempted: bool,
    pub success: Option<bool>,
    pub command: Option<String>,
    pub stdout: String,
    pub stderr: String,
    pub artifacts: Vec<String>,
    #[serde(default)]
    pub diagnostics: Vec<BuildDiagnostic>,
    pub reason: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildDiagnostic {
    pub file: Option<String>,
    pub line: Option<usize>,
    pub level: String,
    pub message: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scores {
    pub correctness: u8,
    pub memory_safety: u8,
    pub concurrency: u8,
    pub os_knowledge: u8,
    pub code_quality: u8,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    High,
    Medium,
    Low,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Clang,
    Ai,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    #[serde(default)]
    pub file: String,
    pub line: usize,
    pub severity: Severity,
    pub source: Source,
    pub title: String,
    pub explanation: String,
    pub os_knowledge: String,
    pub suggestion: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub total_score: u16,
    pub summary: String,
    pub scores: Scores,
    pub issues: Vec<Issue>,
}
impl Review {
    pub fn validate(&self, source_files: &[(String, usize)]) -> Result<(), String> {
        let s = &self.scores;
        let v = [
            s.correctness,
            s.memory_safety,
            s.concurrency,
            s.os_knowledge,
            s.code_quality,
        ];
        if v.iter().any(|x| *x > 20) || v.iter().map(|x| *x as u16).sum::<u16>() != self.total_score
        {
            return Err("AI 评分不合法：每项必须为 0–20，且总分等于分项之和".into());
        }
        if self.summary.trim().is_empty()
            || self.issues.iter().any(|i| {
                i.file.trim().is_empty()
                    || source_files
                        .iter()
                        .find(|(file, _)| file == &i.file)
                        .is_none_or(|(_, lines)| i.line == 0 || i.line > *lines)
                    || [&i.title, &i.explanation, &i.os_knowledge, &i.suggestion]
                        .iter()
                        .any(|s| s.trim().is_empty())
            })
        {
            return Err("AI 报告包含无效行号或空缺字段".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub task_id: String,
    pub filename: String,
    pub status: String,
    #[serde(default)]
    pub created_at: u64,
    pub agent_steps: Vec<Step>,
    pub project: ProjectInfo,
    #[serde(default)]
    pub binary_inspection: Vec<BinaryInfo>,
    #[serde(default)]
    pub kernel_findings: Vec<KernelFinding>,
    pub build: BuildResult,
    pub clang: Option<ClangResult>,
    pub file_diagnostics: Vec<FileDiagnostic>,
    pub review: Option<Review>,
    pub message: Option<String>,
    #[serde(default)]
    pub coverage: Coverage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspection: Option<crate::services::inspection::Inspection>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Coverage {
    pub source_files: usize,
    pub static_total: usize,
    pub static_checked: usize,
    pub static_failed: usize,
    pub static_skipped: usize,
    pub ai_selected_files: usize,
    pub ai_total_files: usize,
    pub ai_bytes: usize,
    pub ai_subset: bool,
    pub ai_files: Vec<String>,
    pub unreadable_files: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExcludedFile {
    pub file: String,
    pub reason: String,
    pub bytes: u64,
}
