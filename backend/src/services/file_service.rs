use std::path::Path;
pub const MAX_UPLOAD_SIZE: usize = 512 * 1024 * 1024;
pub fn validate_upload_size(filename: &str, size: usize) -> Result<(), String> {
    if filename.is_empty()
        || filename.chars().count() > 255
        || filename
            .chars()
            .any(|c| c.is_control() || "/\\:<>\"|?*".contains(c))
    {
        return Err("文件名不能含路径或控制字符，最长 255 个字符；允许中文、空格和逗号".into());
    }
    let ext = Path::new(filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !["c", "h", "zip", "o", "ko", "elf"].contains(&ext.as_str()) {
        return Err("支持 ZIP、C、H、O、KO、ELF；暂不直接展开 RAR/7Z".into());
    }
    if size == 0 || size > MAX_UPLOAD_SIZE {
        return Err("文件不能为空，且不得超过 512 MiB".into());
    }
    Ok(())
}
#[cfg(test)]
pub fn validate_upload(filename: &str, data: &[u8]) -> Result<(), String> {
    validate_upload_size(filename, data.len())
}
pub fn safe_source(bytes: &[u8]) -> Option<String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            let (decoded, _, errors) = encoding_rs::GBK.decode(bytes);
            if errors {
                return None;
            }
            decoded.into_owned()
        }
    };
    let s = text.trim_start_matches('\u{feff}').to_owned();
    if s.contains('\0') {
        None
    } else {
        Some(s)
    }
}

#[cfg(test)]
mod compatibility_tests {
    use super::*;
    #[test]
    fn spaces_and_commas_in_original_names_are_allowed() {
        assert!(validate_upload_size(
            "测试甲TEST0001, 测试乙TEST0002-操作系统大作业.zip",
            380_000_000
        )
        .is_ok());
        assert!(validate_upload_size("测试丙，测试丁-操作系统大作业.zip", 1).is_ok());
        for name in ["../bad.zip", "C:\\bad.zip", "bad\nname.zip"] {
            assert!(validate_upload_size(name, 1).is_err());
        }
        assert!(validate_upload_size("empty.zip", 0).is_err());
        assert!(validate_upload_size("large.zip", MAX_UPLOAD_SIZE + 1).is_err());
    }
}
