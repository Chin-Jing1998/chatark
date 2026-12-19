//! 敏感根目录与路径包含检查（跨平台统一实现，Windows 忽略大小写）。

use crate::app_paths::home_dir;
use std::path::{Component, Path, PathBuf};

/// 纯词法路径规范化（折叠 `.` 与 `..`，不要求路径已存在）。
pub fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn norm_key(path: &Path) -> String {
    let abs = if path.is_absolute() {
        lexical_normalize(path)
    } else if let Ok(cwd) = std::env::current_dir() {
        lexical_normalize(&cwd.join(path))
    } else {
        lexical_normalize(path)
    };
    let s = abs.to_string_lossy().into_owned();
    let trimmed = if s.len() > 1 {
        s.trim_end_matches(['/', '\\']).to_string()
    } else {
        s
    };
    if cfg!(windows) {
        trimmed.to_lowercase()
    } else {
        trimmed
    }
}

fn is_volume_root(path: &Path) -> bool {
    let norm = lexical_normalize(path);
    norm.parent().is_none()
}

/// 判断目标路径是否为禁止作为库根或预览根的敏感个人/系统入口（精确匹配，非前缀匹配）。
pub fn is_dangerous_root(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() {
        return true;
    }
    let norm = lexical_normalize(path);
    if is_volume_root(&norm) {
        return true;
    }
    let candidate = norm_key(&norm);
    let home = home_dir();

    let common_rels = [
        "",
        "Desktop",
        "Documents",
        "Downloads",
        "Movies",
        "Music",
        "Pictures",
        "Public",
        "Library",
        "AppData",
        ".config",
        ".claude",
    ];
    for rel in common_rels {
        let p = if rel.is_empty() {
            home.clone()
        } else {
            home.join(rel)
        };
        if norm_key(&p) == candidate {
            return true;
        }
    }

    #[cfg(target_os = "macos")]
    let os_roots = ["/Applications", "/Library", "/System", "/Users", "/Volumes"];
    #[cfg(target_os = "windows")]
    let os_roots = [
        r"C:\Users",
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\Windows",
    ];
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let os_roots = [
        "/home", "/etc", "/usr", "/var", "/opt", "/srv", "/mnt", "/media",
    ];

    os_roots.iter().any(|r| norm_key(Path::new(r)) == candidate)
}

/// 判断 `child` 是否等于 `root` 或严格位于 `root` 之下。
pub fn is_within(root: &Path, child: &Path) -> bool {
    let a = norm_key(root);
    let b = norm_key(child);
    if b == a {
        return true;
    }
    let sep = std::path::MAIN_SEPARATOR;
    b.starts_with(&format!("{a}{sep}")) || (cfg!(windows) && b.starts_with(&format!("{a}/")))
}

/// 同时尝试规范化符号链接后的包含判定（修复 macOS `/var` -> `/private/var` 场景）。
pub fn is_within_canonical(root: &Path, real_child: &Path) -> bool {
    if is_within(root, real_child) {
        return true;
    }
    if let Ok(real_root) = std::fs::canonicalize(root) {
        return is_within(&real_root, real_child);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_sensitive_roots_and_accepts_subfolders() {
        assert!(is_dangerous_root(Path::new("")));
        assert!(is_dangerous_root(Path::new("/")));
        assert!(is_dangerous_root(&home_dir()));
        assert!(is_dangerous_root(&home_dir().join("Desktop")));
        assert!(!is_dangerous_root(
            &home_dir().join("Desktop").join("my-chatark-lib")
        ));
    }

    #[test]
    fn checks_within_correctly() {
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b")));
        assert!(is_within(Path::new("/a/b"), Path::new("/a/b/c.txt")));
        assert!(!is_within(Path::new("/a/b"), Path::new("/a/bc/d.txt")));
        assert!(!is_within(Path::new("/a/b"), Path::new("/a/b/../c")));
    }
}
