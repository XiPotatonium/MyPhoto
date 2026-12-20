//! 目录级隐藏 Sidecar 持久化（`<dir>/.myphoto/edits.json`）。
//!
//! 设计原则：
//! - **零数据库、天然跨 Win/macOS 漫游**：只记录相对文件名（绑定到具体文件如 `001.tif`，
//!   避免与同组已导出成片 `001.jpg` 冲突），整个文件夹移动或拷到外接硬盘永不断链；
//! - **按需写入**：未编辑过的目录不创建任何文件；参数恢复默认时自动清理对应条目；
//! - **系统隐藏**：macOS 上 `.` 前缀天然隐藏，Windows 上自动设置 `FILE_ATTRIBUTE_HIDDEN`；
//! - **崩溃安全**：按目录加锁 + 唯一临时文件原子 rename。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::models::edit::EditParams;

const SIDECAR_DIR_NAME: &str = ".myphoto";
const SIDECAR_FILE_NAME: &str = "edits.json";
const SIDECAR_VERSION: u32 = 1;

static DIR_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredFileEdit {
    pub updated_at: String,
    pub params: EditParams,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryEditsFile {
    pub version: u32,
    pub files: BTreeMap<String, StoredFileEdit>,
}

impl Default for DirectoryEditsFile {
    fn default() -> Self {
        Self {
            version: SIDECAR_VERSION,
            files: BTreeMap::new(),
        }
    }
}

fn dir_lock(dir: &Path) -> Arc<Mutex<()>> {
    let key = dir.to_path_buf();
    let mut guard = DIR_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

fn sidecar_dir(dir: &Path) -> PathBuf {
    dir.join(SIDECAR_DIR_NAME)
}

fn sidecar_path(dir: &Path) -> PathBuf {
    sidecar_dir(dir).join(SIDECAR_FILE_NAME)
}

fn split_dir_and_filename(file_path: &Path) -> Result<(PathBuf, String), AppError> {
    let dir = file_path
        .parent()
        .ok_or_else(|| AppError::General(format!("无法定位文件所在目录: {}", file_path.display())))?
        .to_path_buf();
    let name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::General(format!("文件名无效: {}", file_path.display())))?
        .to_string();
    Ok((dir, name))
}

fn read_sidecar_unlocked(dir: &Path) -> DirectoryEditsFile {
    let path = sidecar_path(dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return DirectoryEditsFile::default();
    };
    match serde_json::from_str::<DirectoryEditsFile>(&text) {
        Ok(parsed) => parsed,
        Err(err) => {
            log::warn!(
                "[edit_store] sidecar parse failed at {}, falling back to empty: {}",
                path.display(),
                err
            );
            DirectoryEditsFile::default()
        }
    }
}

/// 在 Windows 上为 `.myphoto` 目录设置 `FILE_ATTRIBUTE_HIDDEN`，确保资源管理器默认不可见。
#[cfg(windows)]
fn set_hidden_attribute(path: &Path) {
    use std::os::windows::ffi::OsStrExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
    const INVALID_FILE_ATTRIBUTES: u32 = u32::MAX;

    unsafe extern "system" {
        fn GetFileAttributesW(lp_file_name: *const u16) -> u32;
        fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let attrs = GetFileAttributesW(wide.as_ptr());
        if attrs != INVALID_FILE_ATTRIBUTES && (attrs & FILE_ATTRIBUTE_HIDDEN) == 0 {
            let _ = SetFileAttributesW(wide.as_ptr(), attrs | FILE_ATTRIBUTE_HIDDEN);
        }
    }
}

#[cfg(not(windows))]
fn set_hidden_attribute(_path: &Path) {}

fn write_sidecar_unlocked(dir: &Path, data: &DirectoryEditsFile) -> Result<(), AppError> {
    let hidden_dir = sidecar_dir(dir);
    let target = sidecar_path(dir);

    if data.files.is_empty() {
        // 若所有编辑均已清空，删除 edits.json，保持目录整洁
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        // 若 .myphoto 已空则一并清理
        if hidden_dir.exists() {
            let _ = std::fs::remove_dir(&hidden_dir);
        }
        return Ok(());
    }

    if !hidden_dir.exists() {
        std::fs::create_dir_all(&hidden_dir)?;
        set_hidden_attribute(&hidden_dir);
    }

    let serialized = serde_json::to_string_pretty(data)
        .map_err(|e| AppError::General(format!("序列化编辑参数失败: {}", e)))?;

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = hidden_dir.join(format!("edits-{}-{}.tmp", std::process::id(), seq));
    std::fs::write(&tmp, serialized.as_bytes())?;
    if let Err(err) = std::fs::rename(&tmp, &target) {
        // Windows 下若目标已存在，rename 偶发受占用干扰，做一次安全覆盖回退
        let _ = std::fs::remove_file(&target);
        if let Err(err2) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(AppError::General(format!(
                "写入编辑参数失败: {} / {}",
                err, err2
            )));
        }
    }
    Ok(())
}

/// 读取单个文件的已保存编辑参数（跨 Win/macOS 大小写容错）。
pub fn get_edit_params(file_path: &Path) -> Result<Option<EditParams>, AppError> {
    let (dir, name) = split_dir_and_filename(file_path)?;
    let lock = dir_lock(&dir);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let data = read_sidecar_unlocked(&dir);

    if let Some(entry) = data.files.get(&name) {
        return Ok(Some(entry.params.clone()));
    }
    let lower = name.to_ascii_lowercase();
    for (k, entry) in &data.files {
        if k.to_ascii_lowercase() == lower {
            return Ok(Some(entry.params.clone()));
        }
    }
    Ok(None)
}

/// 保存单个文件的编辑参数。若已恢复为默认恒等状态，自动清理条目并返回 `false`（表示当前无编辑）。
pub fn save_edit_params(
    file_path: &Path,
    params: &EditParams,
    source_is_hdr: bool,
) -> Result<bool, AppError> {
    let (dir, name) = split_dir_and_filename(file_path)?;
    let lock = dir_lock(&dir);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    let mut data = read_sidecar_unlocked(&dir);

    // 移除大小写不同但指向同一文件的旧键
    let lower = name.to_ascii_lowercase();
    let stale_keys: Vec<String> = data
        .files
        .keys()
        .filter(|k| k.as_str() != name.as_str() && k.to_ascii_lowercase() == lower)
        .cloned()
        .collect();
    for k in stale_keys {
        data.files.remove(&k);
    }

    let is_edited = !params.is_identity(source_is_hdr);
    if is_edited {
        data.files.insert(
            name,
            StoredFileEdit {
                updated_at: Utc::now().to_rfc3339(),
                params: params.clone(),
            },
        );
    } else {
        data.files.remove(&name);
    }

    write_sidecar_unlocked(&dir, &data)?;
    Ok(is_edited)
}

/// 删除单个文件的编辑参数（一键重置并清理 sidecar）。
pub fn delete_edit_params(file_path: &Path) -> Result<(), AppError> {
    let (dir, name) = split_dir_and_filename(file_path)?;
    let lock = dir_lock(&dir);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());

    let mut data = read_sidecar_unlocked(&dir);
    let lower = name.to_ascii_lowercase();
    data.files.retain(|k, _| k.to_ascii_lowercase() != lower);
    write_sidecar_unlocked(&dir, &data)
}

/// 供 `list_directory_contents` 使用：毫秒级返回目录内所有存在非默认编辑的小写文件名集合。
pub fn list_edited_filenames_lower(dir: &Path) -> HashSet<String> {
    let path = sidecar_path(dir);
    if !path.exists() {
        return HashSet::new();
    }
    let lock = dir_lock(dir);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let data = read_sidecar_unlocked(dir);
    data.files
        .keys()
        .map(|k| k.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("test_output")
            .join(format!("edit_store_{}_{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_save_read_reset_sidecar_lifecycle() {
        let dir = test_dir("lifecycle");
        let photo = dir.join("001.tif");

        // 初始无 sidecar 文件
        assert!(!sidecar_path(&dir).exists());
        assert!(get_edit_params(&photo).unwrap().is_none());

        // 保存默认恒等参数不创建文件
        let mut params = EditParams::default();
        assert!(!save_edit_params(&photo, &params, false).unwrap());
        assert!(!sidecar_path(&dir).exists());

        // 修改曝光并保存
        params.tone.exposure = 0.75;
        params.wb.temperature = 18.0;
        assert!(save_edit_params(&photo, &params, false).unwrap());
        assert!(sidecar_path(&dir).exists());

        // 大小写容错读取
        let loaded = get_edit_params(&dir.join("001.TIF"))
            .unwrap()
            .expect("case-insensitive lookup should find params");
        assert!((loaded.tone.exposure - 0.75).abs() < 1e-5);
        assert!((loaded.wb.temperature - 18.0).abs() < 1e-5);

        let edited_set = list_edited_filenames_lower(&dir);
        assert!(edited_set.contains("001.tif"));

        // 复位为默认后自动清理 sidecar
        let default_params = EditParams::default();
        assert!(!save_edit_params(&photo, &default_params, false).unwrap());
        assert!(!sidecar_path(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
