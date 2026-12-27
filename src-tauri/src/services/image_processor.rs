use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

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

/// 递归扫描目录树发现的照片组主文件集合（同名 JPG+RAW 在同目录去重为 1 张）。
pub struct RecursivePhotoDiscovery {
    pub primary_paths: Vec<PathBuf>,
    pub folder_count: usize,
    pub direct_photo_count: usize,
    pub cancelled: bool,
}

/// 用于 EXIF 统计读取的同组文件优先级：数值越小越优先（JPG 头部读取最快，其次含 EXIF 的 RAW/TIF）。
fn exif_source_priority(ext: &str) -> u8 {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => 0,
        "raf" | "dng" | "tif" | "tiff" | "fff" | "3f" => 1,
        "png" => 2,
        "bmp" => 3,
        _ => 4,
    }
}

/// 递归遍历目录树，按目录内同名 stem 去重收集每张照片组的最佳 EXIF 读取源文件。
/// 跳过隐藏目录/文件（`.` 开头），并用 canonical 路径集合防止符号链接死循环。
pub fn collect_recursive_photo_groups<F>(
    root_dir: &Path,
    cancel: &AtomicBool,
    mut on_dir_visited: F,
) -> Result<RecursivePhotoDiscovery, std::io::Error>
where
    F: FnMut(usize, usize),
{
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let mut queue: Vec<PathBuf> = vec![root_dir.to_path_buf()];
    let mut primary_paths: Vec<PathBuf> = Vec::new();
    let mut folder_count: usize = 0;
    let mut direct_photo_count: usize = 0;
    let mut is_root = true;

    while let Some(dir) = queue.pop() {
        if cancel.load(Ordering::Relaxed) {
            return Ok(RecursivePhotoDiscovery {
                primary_paths,
                folder_count,
                direct_photo_count,
                cancelled: true,
            });
        }

        if let Ok(canon) = std::fs::canonicalize(&dir) {
            if !visited.insert(canon) {
                continue;
            }
        }

        let entries = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) => {
                if is_root {
                    return Err(e);
                }
                continue;
            }
        };

        if !is_root {
            folder_count += 1;
        }

        // 同目录内按 stem 去重，保留 EXIF 读取优先级最高的文件
        let mut groups: HashMap<String, (u8, PathBuf)> = HashMap::new();
        let mut child_dirs: Vec<PathBuf> = Vec::new();

        for entry in entries.filter_map(|e| e.ok()) {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            let (is_dir, is_file) = if file_type.is_symlink() {
                match std::fs::metadata(&path) {
                    Ok(m) => (m.is_dir(), m.is_file()),
                    Err(_) => continue,
                }
            } else {
                (file_type.is_dir(), file_type.is_file())
            };

            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.starts_with('.') {
                continue;
            }

            if is_dir {
                child_dirs.push(path);
                continue;
            }
            if !is_file {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !is_image_file(ext) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };

            let prio = exif_source_priority(ext);
            let stem_key = stem.to_ascii_lowercase();
            match groups.get_mut(&stem_key) {
                Some((cur_prio, cur_path)) => {
                    if prio < *cur_prio {
                        *cur_prio = prio;
                        *cur_path = path;
                    }
                }
                None => {
                    groups.insert(stem_key, (prio, path));
                }
            }
        }

        if is_root {
            direct_photo_count = groups.len();
            is_root = false;
        }

        primary_paths.extend(groups.into_values().map(|(_, p)| p));
        // 反向压栈以保持大体正序遍历
        child_dirs.reverse();
        queue.extend(child_dirs);

        on_dir_visited(folder_count, primary_paths.len());
    }

    Ok(RecursivePhotoDiscovery {
        primary_paths,
        folder_count,
        direct_photo_count,
        cancelled: false,
    })
}
