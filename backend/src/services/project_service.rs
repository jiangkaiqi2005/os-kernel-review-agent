use crate::models::response::{BinaryInfo, BuildContext, DependencyInfo, ProjectInfo};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_FILES: usize = 10000;
const MAX_UNPACKED: u64 = 100 * 1024 * 1024;
const MAX_NESTING: usize = 3;

fn safe_relative(name: &str) -> Result<PathBuf, String> {
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    if normalized.contains(':')
        || normalized.contains('\0')
        || path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err("压缩包包含不安全路径".into());
    }
    Ok(path.to_path_buf())
}
fn metadata(name: &str) -> bool {
    name.split(['/', '\\'])
        .any(|p| p == "__MACOSX" || p == ".DS_Store" || p.starts_with("._"))
}
fn zip_name(raw: &[u8]) -> String {
    if let Ok(name) = std::str::from_utf8(raw) {
        return name.into();
    }
    let (name, _, _) = encoding_rs::GBK.decode(raw);
    name.into_owned()
}
#[derive(Default)]
struct ExtractionBudget {
    entries: usize,
    bytes: u64,
    archives: usize,
    ignored: usize,
    excluded: Vec<crate::models::response::ExcludedFile>,
}

fn relevant(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let path = Path::new(&lower);
    let base = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    matches!(
        path.extension().and_then(|s| s.to_str()),
        Some(
            "c" | "h"
                | "s"
                | "asm"
                | "inc"
                | "ld"
                | "lds"
                | "mk"
                | "cmake"
                | "cfg"
                | "config"
                | "sh"
                | "py"
                | "zip"
                | "o"
                | "ko"
                | "elf"
                | "out"
                | "obj"
                | "bin"
        )
    ) || matches!(
        base,
        "makefile"
            | "gnumakefile"
            | "cmakelists.txt"
            | "kbuild"
            | "kconfig"
            | ".config"
            | "defconfig"
            | "compile_commands.json"
    )
}
fn exclusion_reason(name: &str) -> Option<&'static str> {
    if metadata(name) {
        return Some("macOS 附带元数据");
    }
    if name.split(['/', '\\']).any(|p| {
        matches!(
            p.to_ascii_lowercase().as_str(),
            ".git" | ".svn" | ".hg" | "__pycache__" | "cmakefiles"
        )
    }) {
        return Some("版本历史或自动生成的构建缓存");
    }
    if !relevant(name) {
        return Some("文档、镜像、安装包或非源码附件，不解压、不执行");
    }
    None
}
fn extract_reader<R: std::io::Read + std::io::Seek>(
    reader: R,
    root: &Path,
    depth: usize,
    budget: &mut ExtractionBudget,
) -> Result<(), String> {
    if depth > MAX_NESTING {
        return Err("ZIP 嵌套超过 3 层限制".into());
    }
    budget.archives += 1;
    let mut archive = zip::ZipArchive::new(reader).map_err(|_| "ZIP 文件损坏或不受支持")?;
    for index in 0..archive.len() {
        budget.entries += 1;
        if budget.entries > MAX_FILES {
            return Err("嵌套 ZIP 总条目数超过 10000 个限制".into());
        }
        let mut item = archive
            .by_index(index)
            .map_err(|_| "读取 ZIP 条目失败（可能加密或已损坏）")?;
        let name = zip_name(item.name_raw());
        let rel = safe_relative(&name)?;
        if item.is_dir() {
            continue;
        }
        if let Some(reason) = exclusion_reason(&name) {
            budget.ignored += 1;
            budget.excluded.push(crate::models::response::ExcludedFile {
                file: name,
                reason: reason.into(),
                bytes: item.size(),
            });
            continue;
        }
        if item.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err("ZIP 不允许包含符号链接".into());
        }
        budget.bytes = budget
            .bytes
            .checked_add(item.size())
            .ok_or("解压大小溢出")?;
        if budget.bytes > MAX_UNPACKED {
            return Err("实际纳入检查的文件累计展开超过 100 MiB；请移除无关附件后重试".into());
        }
        let out = root.join(rel);
        if out.exists() {
            return Err("ZIP 包含重复路径，拒绝覆盖".into());
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|_| "创建 ZIP 目录失败")?;
        }
        let expected = item.size();
        let mut file = std::fs::File::create(&out).map_err(|_| "写入解压文件失败")?;
        let actual = std::io::copy(&mut (&mut item).take(expected.saturating_add(1)), &mut file)
            .map_err(|_| "ZIP 内容损坏或解压失败")?;
        if actual != expected {
            return Err("ZIP 条目实际大小与声明不一致".into());
        }
        drop(file);
        if name.to_ascii_lowercase().ends_with(".zip") {
            let child = out.with_file_name(format!("_zip{}", budget.archives));
            if child.exists() {
                return Err("内层 ZIP 展开目录冲突".into());
            }
            std::fs::create_dir_all(&child).map_err(|_| "创建内层 ZIP 目录失败")?;
            let file = std::fs::File::open(&out).map_err(|_| "读取内层 ZIP 失败")?;
            extract_reader(std::io::BufReader::new(file), &child, depth + 1, budget)?;
        }
    }
    Ok(())
}
#[cfg(test)]
fn extract_zip(
    data: &[u8],
    root: &Path,
    depth: usize,
    budget: &mut ExtractionBudget,
) -> Result<(), String> {
    extract_reader(std::io::Cursor::new(data), root, depth, budget)
}
pub struct UnpackedProject {
    pub root: PathBuf,
    pub note: String,
    pub excluded: Vec<crate::models::response::ExcludedFile>,
}
pub async fn unpack_from_path(
    filename: &str,
    input: &Path,
    folder: &Path,
) -> Result<UnpackedProject, String> {
    let root = folder.join("project");
    tokio::fs::create_dir_all(&root)
        .await
        .map_err(|_| "无法创建工程目录")?;
    if filename.to_ascii_lowercase().ends_with(".zip") {
        let input = input.to_owned();
        let destination = root.clone();
        let budget = tokio::task::spawn_blocking(move || {
            let reader = std::io::BufReader::new(
                std::fs::File::open(input).map_err(|_| "读取上传文件失败")?,
            );
            let mut budget = ExtractionBudget::default();
            extract_reader(reader, &destination, 0, &mut budget)?;
            Ok::<_, String>(budget)
        })
        .await
        .map_err(|_| "解压任务中断")??;
        let note = format!("已展开 {} 个 ZIP，校验 {} 个条目；排除 {} 个元数据/附件，仅展开 {:.1} MiB 纳入检查的文件。排除清单可查看。", budget.archives, budget.entries, budget.ignored, budget.bytes as f64/1048576.0);
        Ok(UnpackedProject {
            root,
            note,
            excluded: budget.excluded,
        })
    } else {
        tokio::fs::copy(input, root.join(filename))
            .await
            .map_err(|_| "保存源码失败")?;
        Ok(UnpackedProject {
            root,
            note: "单文件上传".into(),
            excluded: Vec::new(),
        })
    }
}
#[cfg(test)]
pub async fn unpack_or_store(
    filename: &str,
    bytes: &[u8],
    folder: &Path,
) -> Result<UnpackedProject, String> {
    tokio::fs::create_dir_all(folder)
        .await
        .map_err(|_| "创建测试目录失败")?;
    let path = folder.join("input.upload");
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|_| "写入测试文件失败")?;
    unpack_from_path(filename, &path, folder).await
}

pub fn inspect(
    root: &Path,
    display_name: &str,
) -> Result<(ProjectInfo, Vec<PathBuf>, Vec<BinaryInfo>), String> {
    let mut files = Vec::new();
    let mut sources = Vec::new();
    let mut builds = Vec::new();
    let mut binaries = Vec::new();
    let mut configs = Vec::new();
    for item in walk(root)? {
        let rel = item
            .strip_prefix(root)
            .unwrap_or(&item)
            .to_string_lossy()
            .replace('\\', "/");
        let lower = rel.to_ascii_lowercase();
        if matches!(
            Path::new(&lower).extension().and_then(|x| x.to_str()),
            Some("c" | "h")
        ) && !lower.split('/').any(|p| p == "cmakefiles" || p == ".git")
        {
            sources.push(item.clone())
        };
        if lower.ends_with("makefile")
            || lower.ends_with(".mk")
            || lower.ends_with("cargo.toml")
            || lower.ends_with("cmakelists.txt")
            || lower.ends_with("kbuild")
        {
            builds.push(rel.clone())
        };
        if matches!(
            Path::new(&lower).file_name().and_then(|x| x.to_str()),
            Some("kbuild" | "config" | ".config" | "defconfig")
        ) || lower.ends_with(".config")
            || lower.ends_with(".cfg")
        {
            configs.push(rel.clone())
        };
        if matches!(
            Path::new(&lower).extension().and_then(|x| x.to_str()),
            Some("o" | "ko" | "elf" | "obj" | "out" | "bin")
        ) {
            binaries.push(rel.clone())
        };
        files.push(rel);
    }
    files.sort();
    builds.sort();
    binaries.sort();
    configs.sort();
    // Analyze the final kernel first, then C translation units; generated compiler probes are excluded.
    sources.sort_by_key(|p| {
        let n = p.to_string_lossy().to_ascii_lowercase();
        (
            if n.contains("os_work_uniproton") {
                0
            } else {
                1
            },
            if n.ends_with(".c") { 0 } else { 1 },
            if n.contains("/kernel/") || n.contains("\\kernel\\") {
                0
            } else {
                1
            },
            n,
        )
    });
    let build_context = build_context(root, &builds);
    let dependencies = dependencies(root, &sources);
    let source_text = sources
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect::<String>();
    let kind = if source_text.contains("PRT_Task")
        || source_text.contains("prt_typedef.h")
        || files
            .iter()
            .any(|f| f.to_ascii_lowercase().contains("uniproton"))
    {
        "UniProton / miniEuler ARM64 操作系统工程"
    } else if files.iter().any(|f| f.ends_with(".ko"))
        || files.iter().any(|f| f.eq_ignore_ascii_case("kbuild"))
        || source_text.contains("module_init(")
        || source_text.contains("#include <linux/module.h>")
    {
        "Linux 内核模块"
    } else if files
        .iter()
        .any(|f| f.to_ascii_lowercase().contains("ucore"))
        || source_text.contains("kern_init")
        || source_text.contains("KERNBASE")
    {
        "uCore 操作系统实验"
    } else if !sources.is_empty() && !binaries.is_empty() {
        "源码与编译产物混合工程"
    } else if !sources.is_empty() {
        "C 语言工程"
    } else if !binaries.is_empty() {
        "编译产物工程"
    } else {
        "混合工程"
    };
    let binary_inspection = walk(root)?
        .into_iter()
        .filter_map(|p| inspect_binary(root, &p))
        .collect();
    let project_key = fingerprint(&files, &builds, &binaries);
    Ok((
        ProjectInfo {
            name: display_name.into(),
            project_key,
            project_type: kind.into(),
            source_files: sources.len(),
            files,
            binary_files: binaries,
            build_files: builds,
            config_files: configs,
            build_context,
            dependencies,
            extraction_note: None,
            excluded_files: Vec::new(),
        },
        sources,
        binary_inspection,
    ))
}
fn build_context(root: &Path, build_files: &[String]) -> BuildContext {
    let mut out = BuildContext::default();
    let flag = regex::Regex::new(r"(?:^|\s)(-I\s*[^\s]+|-D\s*[^\s]+|-I[^\s]+|-D[^\s]+)")
        .expect("literal regex");
    let cross = regex::Regex::new(r"(?m)^\s*(?:CROSS_COMPILE|CC)\s*[:?+]?=\s*([^\s#]+)")
        .expect("literal regex");
    for rel in build_files {
        let Ok(text) = std::fs::read_to_string(root.join(rel)) else {
            continue;
        };
        if text.contains("aarch64") {
            out.toolchain_hints.push("aarch64-none-elf".into());
        }
        for cap in flag.captures_iter(&text) {
            let value = cap[1].replace("-I ", "-I").replace("-D ", "-D");
            if let Some(dir) = value.strip_prefix("-I") {
                let clean = dir.trim_matches('"');
                if !clean.is_empty() && !Path::new(clean).is_absolute() && !clean.contains("..") {
                    out.include_dirs.push(clean.replace('\\', "/"))
                }
            } else if let Some(def) = value.strip_prefix("-D") {
                if def
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "_=()!<>+-*/.".contains(c))
                {
                    out.defines.push(def.into())
                }
            }
        }
        for cap in cross.captures_iter(&text) {
            out.toolchain_hints.push(cap[1].to_string())
        }
    }
    out.include_dirs.sort();
    out.include_dirs.dedup();
    out.defines.sort();
    out.defines.dedup();
    out.toolchain_hints.sort();
    out.toolchain_hints.dedup();
    out
}
fn dependencies(root: &Path, sources: &[PathBuf]) -> DependencyInfo {
    let inc =
        regex::Regex::new(r#"(?m)^\s*#\s*include\s*[<\"]([^>\"]+)[>\"]"#).expect("literal regex");
    let mut out = DependencyInfo::default();
    for file in sources {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        for cap in inc.captures_iter(&text) {
            let h = cap[1].replace('\\', "/");
            if cap[0].contains('"') {
                let base = file.parent().unwrap_or(root);
                if base.join(&h).exists() || root.join("include").join(&h).exists() {
                    out.local_includes.push(h)
                } else {
                    out.missing_local_includes.push(h)
                }
            } else {
                out.external_headers.push(h)
            }
        }
    }
    out.local_includes.sort();
    out.local_includes.dedup();
    out.missing_local_includes.sort();
    out.missing_local_includes.dedup();
    out.external_headers.sort();
    out.external_headers.dedup();
    out
}
fn fingerprint(files: &[String], builds: &[String], binaries: &[String]) -> String {
    // Stable, non-secret identity for historical comparison; it never replaces a cryptographic integrity hash.
    let mut names = files.to_vec();
    names.sort();
    let mut h: u64 = 0xcbf29ce484222325;
    for part in names.iter().chain(builds.iter()).chain(binaries.iter()) {
        for b in part.as_bytes().iter().chain([0u8].iter()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{:016x}", h)
}
fn inspect_binary(root: &Path, path: &Path) -> Option<BinaryInfo> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(ext.as_str(), "o" | "ko" | "elf" | "obj" | "out" | "bin") {
        return None;
    };
    let data = std::fs::read(path).ok()?;
    let file = path
        .strip_prefix(root)
        .ok()?
        .to_string_lossy()
        .replace('\\', "/");
    let mut info = BinaryInfo {
        file,
        format: "未知二进制格式".into(),
        architecture: None,
        bits: None,
        symbol_count: None,
        section_names: Vec::new(),
        symbol_preview: Vec::new(),
        undefined_symbols: Vec::new(),
        note: "仅做静态文件结构检查；不会加载或执行二进制文件。".into(),
    };
    if data.len() >= 20 && &data[..4] == b"\x7fELF" {
        let class = data[4];
        let le = data[5] == 1;
        info.format = "ELF".into();
        info.bits = match class {
            1 => Some(32),
            2 => Some(64),
            _ => None,
        };
        let machine = if le {
            u16::from_le_bytes([data[18], data[19]])
        } else {
            u16::from_be_bytes([data[18], data[19]])
        };
        info.architecture = Some(
            match machine {
                3 => "x86",
                40 => "ARM",
                62 => "x86-64",
                183 => "AArch64",
                243 => "RISC-V",
                _ => "未知 ELF 架构",
            }
            .into(),
        );
        let (sections, symbols, undefined, count) = elf_details(&data, class, le);
        info.section_names = sections;
        info.symbol_preview = symbols;
        info.undefined_symbols = undefined;
        info.symbol_count = count;
        info.note = if info.symbol_count.is_some() {
            "已读取 ELF 头与符号表节数量；不会加载或执行该文件。".into()
        } else {
            "已读取 ELF 头；未找到可解析的符号表节。".into()
        };
    } else if data.len() >= 2 {
        let m = u16::from_le_bytes([data[0], data[1]]);
        if matches!(m, 0x014c | 0x8664 | 0xaa64) {
            info.format = "COFF 目标文件".into();
            info.architecture = Some(
                match m {
                    0x014c => "x86",
                    0x8664 => "x86-64",
                    0xaa64 => "AArch64",
                    _ => "未知",
                }
                .into(),
            );
            info.note = "已识别 COFF 目标文件头；不会加载或执行该文件。".into();
        }
    }
    Some(info)
}
fn elf_details(
    data: &[u8],
    class: u8,
    le: bool,
) -> (Vec<String>, Vec<String>, Vec<String>, Option<u64>) {
    let r16 = |i: usize| -> Option<u16> {
        let a = [*data.get(i)?, *data.get(i + 1)?];
        Some(if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    };
    let r32 = |i: usize| -> Option<u32> {
        let a = [
            *data.get(i)?,
            *data.get(i + 1)?,
            *data.get(i + 2)?,
            *data.get(i + 3)?,
        ];
        Some(if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    };
    let r64 = |i: usize| -> Option<u64> {
        let a = [
            *data.get(i)?,
            *data.get(i + 1)?,
            *data.get(i + 2)?,
            *data.get(i + 3)?,
            *data.get(i + 4)?,
            *data.get(i + 5)?,
            *data.get(i + 6)?,
            *data.get(i + 7)?,
        ];
        Some(if le {
            u64::from_le_bytes(a)
        } else {
            u64::from_be_bytes(a)
        })
    };
    let (off, ents, num, str_idx) = if class == 1 {
        match (r32(32), r16(46), r16(48), r16(50)) {
            (Some(a), Some(b), Some(c), Some(d)) => (a as u64, b as u64, c as u64, d as u64),
            _ => return (vec![], vec![], vec![], None),
        }
    } else if class == 2 {
        match (r64(40), r16(58), r16(60), r16(62)) {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b as u64, c as u64, d as u64),
            _ => return (vec![], vec![], vec![], None),
        }
    } else {
        return (vec![], vec![], vec![], None);
    };
    let header = |n: u64| -> Option<(u32, u32, usize, usize, u32, usize)> {
        let at = (off + n * ents) as usize;
        if at.checked_add(ents as usize)? > data.len() {
            return None;
        };
        let name = r32(at)?;
        let ty = r32(at + 4)?;
        let (data_off, size, link, entry) = if class == 1 {
            (
                r32(at + 16)? as usize,
                r32(at + 20)? as usize,
                r32(at + 24)?,
                r32(at + 36)? as usize,
            )
        } else {
            (
                r64(at + 24)? as usize,
                r64(at + 32)? as usize,
                r32(at + 40)?,
                r64(at + 56)? as usize,
            )
        };
        Some((name, ty, data_off, size, link, entry))
    };
    let strtab = header(str_idx)
        .and_then(|(_, _, at, size, _, _)| data.get(at..at.saturating_add(size)))
        .unwrap_or(&[]);
    let name_at = |tab: &[u8], idx: usize| -> Option<String> {
        let rest = tab.get(idx..)?;
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        let s = std::str::from_utf8(&rest[..end]).ok()?.trim();
        if s.is_empty() {
            None
        } else {
            Some(s.into())
        }
    };
    let mut sections = Vec::new();
    let mut symbols = Vec::new();
    let mut undefined = Vec::new();
    let mut count = 0u64;
    for n in 0..num {
        let Some((name, ty, _, size, link, entry)) = header(n) else {
            break;
        };
        if let Some(s) = name_at(strtab, name as usize) {
            if sections.len() < 32 {
                sections.push(s)
            }
        };
        if (ty == 2 || ty == 11) && entry > 0 {
            count += size as u64 / entry as u64;
            let Some((_, _, str_at, str_size, _, _)) = header(link as u64) else {
                continue;
            };
            let strings = data
                .get(str_at..str_at.saturating_add(str_size))
                .unwrap_or(&[]);
            for i in 0..(size / entry).min(64) {
                let at = header(n).map(|x| x.2).unwrap_or(0) + i * entry;
                let Some(sym_name) = r32(at).and_then(|x| name_at(strings, x as usize)) else {
                    continue;
                };
                let shndx = if class == 1 {
                    r16(at + 14)
                } else {
                    r16(at + 6)
                }
                .unwrap_or(1);
                if shndx == 0 {
                    if undefined.len() < 24 {
                        undefined.push(sym_name)
                    }
                } else if symbols.len() < 24 {
                    symbols.push(sym_name)
                }
            }
        }
    }
    sections.sort();
    sections.dedup();
    symbols.sort();
    symbols.dedup();
    undefined.sort();
    undefined.dedup();
    (sections, symbols, undefined, Some(count))
}
#[allow(dead_code)]
fn elf_symbol_count(data: &[u8], class: u8, le: bool) -> Option<u64> {
    let rd16 = |i: usize| -> Option<u16> {
        let a = [*data.get(i)?, *data.get(i + 1)?];
        Some(if le {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        })
    };
    let rd32 = |i: usize| -> Option<u32> {
        let a = [
            *data.get(i)?,
            *data.get(i + 1)?,
            *data.get(i + 2)?,
            *data.get(i + 3)?,
        ];
        Some(if le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    };
    let rd64 = |i: usize| -> Option<u64> {
        let a = [
            *data.get(i)?,
            *data.get(i + 1)?,
            *data.get(i + 2)?,
            *data.get(i + 3)?,
            *data.get(i + 4)?,
            *data.get(i + 5)?,
            *data.get(i + 6)?,
            *data.get(i + 7)?,
        ];
        Some(if le {
            u64::from_le_bytes(a)
        } else {
            u64::from_be_bytes(a)
        })
    };
    let (off, ents, num) = if class == 1 {
        (rd32(32)? as u64, rd16(46)? as u64, rd16(48)? as u64)
    } else if class == 2 {
        (rd64(40)?, rd16(58)? as u64, rd16(60)? as u64)
    } else {
        return None;
    };
    if ents == 0 {
        return None;
    };
    let mut total = 0;
    let mut found = false;
    for n in 0..num {
        let at = (off + n * ents) as usize;
        if at.checked_add(ents as usize)? > data.len() {
            break;
        };
        let ty = rd32(at)?;
        if ty == 2 || ty == 11 {
            let (size, entry) = if class == 1 {
                (rd32(at + 20)? as u64, rd32(at + 36)? as u64)
            } else {
                (rd64(at + 32)?, rd64(at + 56)?)
            };
            if entry > 0 {
                total += size / entry;
                found = true
            }
        }
    }
    if found {
        Some(total)
    } else {
        None
    }
}
fn walk(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(dir).map_err(|_| "读取工程目录失败")? {
            let p = e.map_err(|_| "读取工程条目失败")?.path();
            if p.is_dir() {
                stack.push(p)
            } else {
                out.push(p)
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod archive_tests {
    use super::*;
    use std::io::Write;
    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, content) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }
    #[tokio::test]
    async fn nested_course_package_discovers_sources_and_cmake() {
        let temp =
            std::env::temp_dir().join(format!("kernel-archive-test-{}", uuid::Uuid::new_v4()));
        let inner = zip(&[
            ("lab/src/main.c", b"int main(void) { return 0; }"),
            ("lab/src/CMakeLists.txt", b"project(miniEuler C)"),
            ("__MACOSX/._main.c", b"not source"),
        ]);
        let outer = zip(&[("作业/源码.zip", &inner), ("作业/报告.docx", b"document")]);
        let unpacked = unpack_or_store("课程作业.zip", &outer, &temp)
            .await
            .unwrap();
        let (project, sources, _) = inspect(&unpacked.root, "课程作业.zip").unwrap();
        assert_eq!(sources.len(), 1);
        assert!(project
            .build_files
            .iter()
            .any(|f| f.ends_with("CMakeLists.txt")));
        assert!(!project.files.iter().any(|f| f.contains("__MACOSX")));
        assert!(unpacked.note.contains("2 个 ZIP"));
        assert!(project.files.iter().any(|f| f.starts_with("作业/")));
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn traversal_and_windows_paths_are_rejected() {
        for name in [
            "../escape.c",
            "/etc/passwd",
            "C:/escape.c",
            "safe/../../escape",
            "..\\escape.c",
        ] {
            assert!(safe_relative(name).is_err(), "{name}");
        }
        assert_eq!(
            safe_relative("src\\main.c").unwrap(),
            PathBuf::from("src/main.c")
        );
    }
    #[test]
    fn global_budget_applies_across_nested_archives() {
        let temp =
            std::env::temp_dir().join(format!("kernel-budget-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).unwrap();
        let mut budget = ExtractionBudget {
            bytes: MAX_UNPACKED - 1,
            ..Default::default()
        };
        assert!(
            extract_zip(&zip(&[("main.c", b"two")]), &temp, 0, &mut budget)
                .unwrap_err()
                .contains("100 MiB")
        );
        let mut budget = ExtractionBudget::default();
        assert!(extract_zip(&[], &temp, MAX_NESTING + 1, &mut budget)
            .unwrap_err()
            .contains("3 层"));
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn malformed_inner_zip_does_not_claim_success() {
        let temp =
            std::env::temp_dir().join(format!("kernel-broken-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&temp).unwrap();
        let mut budget = ExtractionBudget::default();
        assert!(
            extract_zip(&zip(&[("inner.zip", b"broken")]), &temp, 0, &mut budget)
                .unwrap_err()
                .contains("损坏")
        );
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[tokio::test]
    async fn attachments_and_git_objects_are_not_extracted_as_source() {
        let temp =
            std::env::temp_dir().join(format!("kernel-filter-test-{}", uuid::Uuid::new_v4()));
        let data = zip(&[
            ("project/src/main.c", b"int value(void) { return 1; }"),
            ("project/.git/objects/pack/history.pack", b"git history"),
            ("report.docx", b"document"),
            ("system.img", b"disk image"),
        ]);
        let unpacked = unpack_or_store("含附件的作业.zip", &data, &temp)
            .await
            .unwrap();
        assert_eq!(unpacked.excluded.len(), 3);
        assert!(unpacked.root.join("project/src/main.c").is_file());
        assert!(!unpacked.root.join("system.img").exists());
        assert!(!unpacked.root.join("project/.git").exists());
        std::fs::remove_dir_all(temp).unwrap();
    }
    #[test]
    fn zip_names_support_utf8_and_gbk_without_cp437_garbling() {
        assert_eq!(zip_name("课程源码/main.c".as_bytes()), "课程源码/main.c");
        let (raw, _, _) = encoding_rs::GBK.encode("课程源码/main.c");
        assert_eq!(zip_name(&raw), "课程源码/main.c");
    }
}
