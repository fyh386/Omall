//! 桌面项落盘操作：拖放/外部拖入时的唯一目标名与移动（跨卷回退复制后删除）。

use std::fs;
use std::path::{Path, PathBuf};

const MAX_UNIQUE_ATTEMPTS: u32 = 10_000;

/// 目标目录下的唯一名称：重名时生成 `stem (1).ext`。
pub fn unique_target(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let is_dir_like = p.extension().is_none();
    for i in 1..MAX_UNIQUE_ATTEMPTS {
        let cand = if is_dir_like {
            dir.join(format!("{stem} ({i})"))
        } else {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            dir.join(format!("{stem} ({i}).{ext}"))
        };
        if !cand.exists() {
            return cand;
        }
    }
    dir.join(format!("{stem}-{}", crate::desktop::store::now_secs()))
}

fn is_link_like(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let meta =
        fs::symlink_metadata(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if is_link_like(&meta) {
        return Err(format!("不支持复制或移动链接/联接点：{}", src.display()));
    }
    if meta.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("创建目录失败：{e}"))?;
        for ent in fs::read_dir(src).map_err(|e| format!("读取目录失败：{e}"))? {
            let ent = ent.map_err(|e| format!("读取目录项失败：{e}"))?;
            copy_recursive(&ent.path(), &dst.join(ent.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
        }
        fs::copy(src, dst).map_err(|e| format!("复制 {} 失败：{e}", src.display()))?;
        Ok(())
    }
}

fn remove_source(src: &Path) -> Result<(), String> {
    let meta =
        fs::symlink_metadata(src).map_err(|e| format!("读取 {} 失败：{e}", src.display()))?;
    if is_link_like(&meta) {
        return fs::remove_file(src)
            .or_else(|_| fs::remove_dir(src))
            .map_err(|e| format!("删除链接失败：{e}"));
    }
    if meta.is_dir() {
        fs::remove_dir_all(src).map_err(|e| format!("删除源目录失败：{e}"))
    } else {
        fs::remove_file(src).map_err(|e| format!("删除源文件失败：{e}"))
    }
}

/// 把文件或文件夹移动到目标目录（重名自动改名）；同卷优先重命名，跨卷复制后校验再删除源。
pub fn move_into_dir(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("源路径不存在：{}", src.display()));
    }
    fs::create_dir_all(dest_dir).map_err(|e| format!("创建目标目录失败：{e}"))?;
    let same_parent = match (src.parent(), fs::canonicalize(dest_dir)) {
        (Some(parent), Ok(dest)) => fs::canonicalize(parent).map(|p| p == dest).unwrap_or(false),
        _ => false,
    };
    if same_parent {
        return Ok(src.to_path_buf());
    }
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| "无法移动磁盘根目录".to_string())?;
    let dst = unique_target(dest_dir, &name);
    match fs::rename(src, &dst) {
        Ok(()) => Ok(dst),
        Err(_) => {
            copy_recursive(src, &dst)?;
            remove_source(src)?;
            Ok(dst)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("omall_desktop_ops_{tag}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unique_target_renames_conflicts() {
        let dir = tmp("unique");
        fs::write(dir.join("a.txt"), b"1").unwrap();
        fs::write(dir.join("a (1).txt"), b"2").unwrap();
        assert_eq!(unique_target(&dir, "a.txt"), dir.join("a (2).txt"));
        fs::create_dir_all(dir.join("docs")).unwrap();
        assert_eq!(unique_target(&dir, "docs"), dir.join("docs (1)"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_into_dir_handles_files_folders_and_conflicts() {
        let base = tmp("move");
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        fs::create_dir_all(src_dir.join("folder")).unwrap();
        fs::write(src_dir.join("folder").join("x.txt"), b"x").unwrap();
        fs::write(src_dir.join("note.txt"), b"hello").unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(dst_dir.join("note.txt"), b"existing").unwrap();

        let moved_file = move_into_dir(&src_dir.join("note.txt"), &dst_dir).unwrap();
        assert_eq!(moved_file, dst_dir.join("note (1).txt"));
        assert_eq!(fs::read(&moved_file).unwrap(), b"hello");
        assert!(!src_dir.join("note.txt").exists());

        let moved_dir = move_into_dir(&src_dir.join("folder"), &dst_dir).unwrap();
        assert_eq!(moved_dir, dst_dir.join("folder"));
        assert_eq!(
            fs::read(dst_dir.join("folder").join("x.txt")).unwrap(),
            b"x"
        );
        assert!(!src_dir.join("folder").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
