use std::{env, path::PathBuf};

#[derive(Clone)]
pub struct Config {
    pub root: PathBuf,
    pub clang: String,
    pub api_key: Option<String>,
    pub base_url: String,
    pub model: String,
}
impl Config {
    pub fn load() -> Self {
        let root = project_root();
        let _ = dotenvy::from_path(root.join(".env"));
        let clang = env::var("CLANG_PATH").unwrap_or_else(|_| {
            let windows = PathBuf::from(r"C:\Program Files\LLVM\bin\clang.exe");
            if cfg!(windows) && windows.exists() {
                windows.to_string_lossy().into_owned()
            } else {
                "clang".into()
            }
        });
        Self {
            root,
            clang,
            api_key: env::var("DEEPSEEK_API_KEY")
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.trim().is_empty() && s != "your_key_here"),
            base_url: nonempty_or(
                env::var("DEEPSEEK_BASE_URL").ok(),
                "https://api.deepseek.com",
            ),
            model: nonempty_or(env::var("DEEPSEEK_MODEL").ok(), "deepseek-flash"),
        }
    }
}

// Resolve assets beside the running project, including copied debug/release binaries.
// The build machine's path is only a fallback for an installed binary.
fn project_root() -> PathBuf {
    let compiled = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().and_then(find_project_root))
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .and_then(|cwd| find_project_root(&cwd))
        })
        .unwrap_or(compiled)
}

fn find_project_root(start: &std::path::Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|path| {
            path.join("frontend/index.html").is_file() && path.join("backend/include").is_dir()
        })
        .map(std::path::Path::to_path_buf)
}

fn nonempty_or(value: Option<String>, default: &str) -> String {
    value
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| default.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_assets_from_project_and_nested_directories() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        for start in [
            root.clone(),
            root.join("backend"),
            root.join("target/debug"),
        ] {
            assert_eq!(find_project_root(&start), Some(root.clone()));
        }
    }

    #[test]
    fn empty_settings_fall_back_and_configured_model_wins() {
        assert_eq!(nonempty_or(None, "fallback"), "fallback");
        assert_eq!(nonempty_or(Some("  ".into()), "fallback"), "fallback");
        assert_eq!(
            nonempty_or(Some(" configured-model ".into()), "fallback"),
            "configured-model"
        );
    }
}
