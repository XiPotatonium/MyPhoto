use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::models::image::{DirectoryContents, FolderItem, ImageGroup};
use crate::services::edit_store;

const IMAGE_EXTENSIONS_JPG: &[&str] = &["jpg", "jpeg", "png"];
const IMAGE_EXTENSIONS_RAW: &[&str] = &["raf", "tif", "tiff", "bmp", "dng", "fff", "3f"];

fn is_image_file(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    IMAGE_EXTENSIONS_JPG.contains(&lower.as_str()) || IMAGE_EXTENSIONS_RAW.contains(&lower.as_str())
}

fn is_jpg_ext(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    IMAGE_EXTENSIONS_JPG.contains(&lower.as_str())
}

fn is_raw_ext(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    IMAGE_EXTENSIONS_RAW.contains(&lower.as_str())
}

fn is_jpeg_only_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg")
}

/// 单次 `read_dir` 遍历目录，同时收集子文件夹与图片组：
/// 1. 使用 `entry.file_type()` 避免额外的 `stat` 系统调用；
/// 2. 所有直属子文件夹的封面/计数扫描通过 `rayon` 并行执行；
/// 3. 不再阻塞打开所有 JPG 做 HDR 头检测——`is_hdr` 与 EXIF 合并在异步阶段单次打开文件头完成，
///    让进入目录的首屏响应达到毫秒级。
pub fn list_directory_contents(dir_path: &Path) -> Result<DirectoryContents, std::io::Error> {
    let mut subdirs: Vec<(String, PathBuf)> = Vec::new();
    let mut groups: HashMap<String, ImageGroup> = HashMap::new();
    let edited_lower = edit_store::list_edited_filenames_lower(dir_path);

    for entry in std::fs::read_dir(dir_path)?.filter_map(|e| e.ok()) {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();

        // 符号链接按目标类型判断
        let (is_dir, is_file) = if file_type.is_symlink() {
            match std::fs::metadata(&path) {
                Ok(m) => (m.is_dir(), m.is_file()),
                Err(_) => continue,
            }
        } else {
            (file_type.is_dir(), file_type.is_file())
        };

        if is_dir {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            // 隐藏目录不展示，与资源管理器习惯一致
            if !name.starts_with('.') {
                subdirs.push((name.to_string(), path));
            }
            continue;
        }

        if !is_file {
            continue;
        }

        // 过滤 macOS 外接硬盘生成的 AppleDouble 元数据文件（`._*`）和隐藏文件
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            if fname.starts_with('.') {
                continue;
            }
        }

        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !is_image_file(ext) {
            continue;
        }
        let Some(base_name) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };

        let base_name = base_name.to_string();
        let path_str = path.to_string_lossy().to_string();
        let metadata = entry.metadata().ok();

        let modified_time = metadata
            .as_ref()
            .and_then(|m| m.modified().ok())
            .map(|t| {
                let datetime: chrono::DateTime<chrono::Local> = t.into();
                datetime.format("%Y-%m-%d %H:%M:%S").to_string()
            });

        let file_created_time = metadata
            .as_ref()
            .and_then(|m| m.created().ok())
            .map(|t| {
                let datetime: chrono::DateTime<chrono::Local> = t.into();
                datetime.format("%Y-%m-%d %H:%M:%S").to_string()
            });

        let group = groups.entry(base_name.clone()).or_insert_with(|| ImageGroup {
            base_name,
            jpg_path: None,
            raw_path: None,
            all_paths: Vec::new(),
            file_count: 0,
            is_hdr: false,
            edited_paths: Vec::new(),
            modified_time: None,
            file_created_time: None,
            exif_info: None,
        });

        group.all_paths.push(path_str.clone());
        group.file_count = group.all_paths.len() as u32;
        if let Some(fname) = path.file_name().and_then(|n| n.to_str()) {
            if edited_lower.contains(&fname.to_ascii_lowercase()) {
                group.edited_paths.push(path_str.clone());
            }
        }

        if is_jpg_ext(ext) {
            // 同组若同时存在 .jpg 与 .png，优先以 .jpg/.jpeg 作为主展示压缩图
            let replace = group.jpg_path.is_none() || is_jpeg_only_ext(ext);
            if replace {
                group.jpg_path = Some(path_str);
            }
        } else if is_raw_ext(ext) && group.raw_path.is_none() {
            group.raw_path = Some(path_str);
        }

        if modified_time.is_some()
            && (group.modified_time.is_none()
                || modified_time.as_ref() > group.modified_time.as_ref())
        {
            group.modified_time = modified_time;
        }

        if file_created_time.is_some()
            && (group.file_created_time.is_none()
                || file_created_time.as_ref() < group.file_created_time.as_ref())
        {
            group.file_created_time = file_created_time;
        }
    }

    // 并行扫描直属子目录的封面图与直属照片数量（严格只看一层，不递归孙目录）
    let mut folders: Vec<FolderItem> = subdirs
        .into_par_iter()
        .map(|(name, path)| scan_single_folder(name, path))
        .collect();
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    let images: Vec<ImageGroup> = groups.into_values().collect();

    Ok(DirectoryContents { folders, images })
}

fn scan_single_folder(name: String, path: PathBuf) -> FolderItem {
    fn smaller(current: &Option<String>, candidate: &str) -> bool {
        match current {
            Some(c) => candidate < c.as_str(),
            None => true,
        }
    }

    let mut stems: HashSet<String> = HashSet::new();
    let mut cover_compressed: Option<String> = None;
    let mut cover_any: Option<String> = None;

    if let Ok(children) = std::fs::read_dir(&path) {
        for child in children.filter_map(|e| e.ok()) {
            let is_file = child
                .file_type()
                .map(|ft| {
                    if ft.is_symlink() {
                        child.path().is_file()
                    } else {
                        ft.is_file()
                    }
                })
                .unwrap_or(false);
            if !is_file {
                continue;
            }
            let child_path = child.path();
            if let Some(fname) = child_path.file_name().and_then(|n| n.to_str()) {
                if fname.starts_with('.') {
                    continue;
                }
            }
            let Some(ext) = child_path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !is_image_file(ext) {
                continue;
            }
            if let Some(stem) = child_path.file_stem().and_then(|s| s.to_str()) {
                stems.insert(stem.to_string());
            }
            let path_str = child_path.to_string_lossy().to_string();
            if is_jpg_ext(ext) && smaller(&cover_compressed, &path_str) {
                cover_compressed = Some(path_str.clone());
            }
            if smaller(&cover_any, &path_str) {
                cover_any = Some(path_str);
            }
        }
    }

    FolderItem {
        name,
        path: path.to_string_lossy().to_string(),
        photo_count: stems.len(),
        cover_path: cover_compressed.or(cover_any),
    }
}
