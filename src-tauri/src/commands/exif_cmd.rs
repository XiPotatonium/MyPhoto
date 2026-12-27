use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::error::AppError;
use crate::models::exif::{ExifInfo, ExifWriteRequest};
use crate::services::{exif_service, image_processor};

use super::{
    TaskProgressEvent, batch_concurrency, is_load_session_active, validate_dir_path,
    validate_file_path,
};

#[tauri::command]
pub async fn read_exif(file_path: String) -> Result<ExifInfo, AppError> {
    tokio::task::spawn_blocking(move || {
        let path = validate_file_path(&file_path)?;
        exif_service::read_exif(&path)
    })
    .await
    .map_err(|e| AppError::General(format!("read_exif task failed: {}", e)))?
}

/// 批量元数据读取的单项输入。
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExifBatchItem {
    pub base_name: String,
    pub file_path: String,
}

/// 批量元数据读取的单项结果（包含 EXIF 与单次打开顺带识别出的 isHdr）。
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExifBatchResult {
    pub base_name: String,
    pub exif_info: Option<ExifInfo>,
    pub is_hdr: bool,
    pub error: Option<String>,
}

/// 聚合批量事件负载（事件名 `exif-batch-ready`），减少 IPC 序列化与 Vue 重渲染次数。
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ExifBatchEvent {
    session_id: String,
    items: Vec<ExifBatchResult>,
}

const METADATA_FLUSH_BATCH_SIZE: usize = 32;

/// 异步并行读取目录图片的 EXIF 与 Ultra HDR 标记（JPEG 单次文件打开完成），
/// 按批次聚合通过 `exif-batch-ready` 事件推送前端，不再重复返回全量 Vec。
#[tauri::command]
pub async fn read_exif_batch(
    app: AppHandle,
    items: Vec<ExifBatchItem>,
    session_id: String,
) -> Result<(), AppError> {
    tokio::task::spawn_blocking(move || {
        if items.is_empty() || !is_load_session_active(&session_id) {
            return;
        }

        let pending: Mutex<Vec<ExifBatchResult>> =
            Mutex::new(Vec::with_capacity(METADATA_FLUSH_BATCH_SIZE));

        items.par_iter().for_each(|item| {
            if !is_load_session_active(&session_id) {
                return;
            }
            let path = PathBuf::from(&item.file_path);
            let res = match exif_service::read_metadata(&path) {
                Ok((info, is_hdr)) => ExifBatchResult {
                    base_name: item.base_name.clone(),
                    exif_info: Some(info),
                    is_hdr,
                    error: None,
                },
                Err(e) => ExifBatchResult {
                    base_name: item.base_name.clone(),
                    exif_info: None,
                    is_hdr: false,
                    error: Some(e.to_string()),
                },
            };

            let flush_batch = {
                let mut buf = pending.lock().unwrap_or_else(|e| e.into_inner());
                buf.push(res);
                if buf.len() >= METADATA_FLUSH_BATCH_SIZE {
                    Some(std::mem::take(&mut *buf))
                } else {
                    None
                }
            };

            if let Some(batch) = flush_batch {
                if is_load_session_active(&session_id) {
                    let _ = app.emit(
                        "exif-batch-ready",
                        ExifBatchEvent {
                            session_id: session_id.clone(),
                            items: batch,
                        },
                    );
                }
            }
        });

        let remaining = pending
            .into_inner()
            .unwrap_or_else(|e| e.into_inner());
        if !remaining.is_empty() && is_load_session_active(&session_id) {
            let _ = app.emit(
                "exif-batch-ready",
                ExifBatchEvent {
                    session_id,
                    items: remaining,
                },
            );
        }
    })
    .await
    .map_err(|e| AppError::General(format!("read_exif_batch task failed: {}", e)))?;

    Ok(())
}

/// 为照片组写入星级评分：同步写入组内所有支持 EXIF 的文件（JPG + RAW），
/// 并直接返回更新后的主文件 `ExifInfo`，省去前端二次 `read_exif` IPC。
#[tauri::command]
pub async fn write_rating(
    file_paths: Vec<String>,
    rating: u8,
) -> Result<Option<ExifInfo>, AppError> {
    if rating > 5 {
        return Err(AppError::General("Rating must be 0-5".to_string()));
    }
    if file_paths.is_empty() {
        return Ok(None);
    }

    tokio::task::spawn_blocking(move || {
        let req = ExifWriteRequest {
            rating: Some(rating),
            ..Default::default()
        };

        let mut primary_written: Option<PathBuf> = None;
        let mut last_err: Option<AppError> = None;

        for raw in &file_paths {
            let path = match validate_file_path(raw) {
                Ok(p) => p,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };
            // BMP 等不支持写 EXIF 的格式在多文件组内跳过，不阻断同组 JPG 写入
            let is_bmp = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("bmp"))
                .unwrap_or(false);
            if is_bmp && file_paths.len() > 1 {
                continue;
            }

            let canonical = path.to_string_lossy().to_string();
            match exif_service::write_exif_fields(&[canonical], &req) {
                Ok(()) => {
                    if primary_written.is_none() {
                        primary_written = Some(path);
                    }
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        match primary_written {
            Some(primary) => Ok(exif_service::read_exif(&primary).ok()),
            None => Err(last_err.unwrap_or_else(|| {
                AppError::General("No writable image file in group".to_string())
            })),
        }
    })
    .await
    .map_err(|e| AppError::General(format!("write_rating task failed: {}", e)))?
}

/// 批量写 EXIF 的单项结果（携带回读后的 `exifInfo`，前端无需串行再查一次）。
#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExifWriteResult {
    pub file_path: String,
    pub success: bool,
    pub error: Option<String>,
    pub exif_info: Option<ExifInfo>,
}

fn file_name_of(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .to_string()
}

/// 批量写 EXIF 并逐项推送 `task-progress` 进度。
/// 可选 `datetime_overrides`（与 `file_paths` 一一对应）用于在多选逐张递增时间时为每张照片组写入独立时间戳。
#[tauri::command]
pub async fn write_exif_fields_batch(
    app: AppHandle,
    task_id: String,
    file_paths: Vec<String>,
    fields: ExifWriteRequest,
    datetime_overrides: Option<Vec<Option<String>>>,
) -> Result<Vec<ExifWriteResult>, AppError> {
    let total = file_paths.len();
    if total == 0 {
        return Ok(Vec::new());
    }

    let processed = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicUsize::new(0));
    let concurrency = batch_concurrency(total);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut join_set = JoinSet::new();

    for (index, raw_path) in file_paths.into_iter().enumerate() {
        let app = app.clone();
        let task_id = task_id.clone();
        let processed = Arc::clone(&processed);
        let failed = Arc::clone(&failed);
        let sem = Arc::clone(&semaphore);
        let request = fields.clone();
        let dt_override = datetime_overrides
            .as_ref()
            .and_then(|v| v.get(index))
            .cloned()
            .flatten();

        join_set.spawn(async move {
            let _permit = sem.acquire().await.unwrap();
            let display = file_name_of(&raw_path);
            let input = raw_path.clone();

            let outcome = tokio::task::spawn_blocking(move || -> Result<Option<ExifInfo>, AppError> {
                let path = validate_file_path(&input)?;
                let mut effective_req = request;
                if let Some(dt) = dt_override {
                    effective_req.datetime = Some(dt);
                }

                // 若指定了按画幅系数自动换算等效焦距（且未手填固定等效焦距），
                // 则读取本文件物理焦距（或本次新写入的物理焦距）× 系数写入 FocalLengthIn35mmFilm。
                if effective_req.focal_length_35mm.is_none() {
                    if let Some(factor) = effective_req.focal_length_crop_factor {
                        if factor.is_finite() && factor > 0.0 {
                            let phys_fl = effective_req.focal_length.or_else(|| {
                                exif_service::read_exif(&path)
                                    .ok()
                                    .and_then(|e| e.focal_length)
                            });
                            if let Some(fl) = phys_fl.filter(|&v| v.is_finite() && v > 0.0) {
                                let equiv = (fl * factor).round().clamp(1.0, 65535.0) as u16;
                                effective_req.focal_length_35mm = Some(equiv);
                            }
                        }
                    }
                }

                if !effective_req.has_direct_fields() {
                    return Ok(exif_service::read_exif(&path).ok());
                }

                let canonical = path.to_string_lossy().to_string();
                exif_service::write_exif_fields(&[canonical], &effective_req)?;
                Ok(exif_service::read_exif(&path).ok())
            })
            .await;

            let result = match outcome {
                Ok(Ok(exif_info)) => ExifWriteResult {
                    file_path: raw_path,
                    success: true,
                    error: None,
                    exif_info,
                },
                Ok(Err(error)) => ExifWriteResult {
                    file_path: raw_path,
                    success: false,
                    error: Some(error.to_string()),
                    exif_info: None,
                },
                Err(error) => ExifWriteResult {
                    file_path: raw_path,
                    success: false,
                    error: Some(format!("写入任务异常: {}", error)),
                    exif_info: None,
                },
            };

            if !result.success {
                failed.fetch_add(1, Ordering::Relaxed);
            }

            let done = processed.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = app.emit(
                "task-progress",
                TaskProgressEvent {
                    task_id,
                    kind: "exif".to_string(),
                    processed: done,
                    total,
                    current: Some(display),
                    failed: failed.load(Ordering::Relaxed),
                },
            );

            (index, result)
        });
    }

    let mut collected = Vec::with_capacity(total);
    while let Some(res) = join_set.join_next().await {
        if let Ok(item) = res {
            collected.push(item);
        }
    }

    collected.sort_by_key(|(index, _)| *index);
    Ok(collected.into_iter().map(|(_, result)| result).collect())
}

// ── 递归文件夹焦段统计（纯后台并行计算，不落盘，支持进度事件与即时取消） ───────────

static ACTIVE_FOCAL_SCANS: LazyLock<Mutex<HashMap<String, Arc<AtomicBool>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FolderFocalScanProgress {
    pub scan_id: String,
    pub dir_path: String,
    /// `"discovering"` | `"scanning"`
    pub phase: String,
    pub processed: usize,
    pub total: usize,
    pub folders_scanned: usize,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FocalStatRecord {
    pub focal_length_35mm: Option<u16>,
    pub focal_length: Option<f32>,
    pub film_format: Option<String>,
    pub film_stock: Option<String>,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub focal_plane_crop_factor: Option<f32>,
    pub count: u32,
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FolderFocalScanResult {
    pub dir_path: String,
    pub total_photos: usize,
    pub direct_photo_count: usize,
    pub folder_count: usize,
    pub failed_files: usize,
    pub min_date: Option<String>,
    pub max_date: Option<String>,
    pub records: Vec<FocalStatRecord>,
    pub cancelled: bool,
}

/// 将 EXIF `YYYY:MM:DD HH:MM:SS` 或 `YYYY-MM-DD...` 规范提取为 `YYYY-MM-DD`。
fn extract_iso_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 10 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    let is_sep = |b: u8| b == b':' || b == b'-' || b == b'/';
    if !bytes[0..4].iter().all(|b| b.is_ascii_digit())
        || !is_sep(bytes[4])
        || !bytes[5..7].iter().all(|b| b.is_ascii_digit())
        || !is_sep(bytes[7])
        || !bytes[8..10].iter().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let year: u16 = trimmed[0..4].parse().ok()?;
    let month: u8 = trimmed[5..7].parse().ok()?;
    let day: u8 = trimmed[8..10].parse().ok()?;
    if year < 1900 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{:04}-{:02}-{:02}", year, month, day))
}

#[tauri::command]
pub fn cancel_folder_focal_scan(scan_id: String) {
    if let Ok(map) = ACTIVE_FOCAL_SCANS.lock() {
        if let Some(flag) = map.get(&scan_id) {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

/// 异步递归统计指定目录及所有子目录下照片的焦段原始聚合元数据。
/// 返回按 `(focal_35mm, focal_x10, make, model, focal_plane_crop_x100)` 压缩聚合后的轻量记录，
/// 前端缓存后可在用户调整机身画幅映射时瞬时重算而无需再次读盘。
#[tauri::command]
pub async fn scan_folder_focal_stats(
    app: AppHandle,
    dir_path: String,
    scan_id: String,
) -> Result<FolderFocalScanResult, AppError> {
    let root_path = validate_dir_path(&dir_path)?;
    let cancel_flag = Arc::new(AtomicBool::new(false));
    {
        let mut map = ACTIVE_FOCAL_SCANS
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.insert(scan_id.clone(), Arc::clone(&cancel_flag));
    }

    let scan_id_cleanup = scan_id.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<FolderFocalScanResult, AppError> {
        let last_emit = Mutex::new(Instant::now() - Duration::from_millis(200));

        let emit_progress = |phase: &str, processed: usize, total: usize, folders_scanned: usize, force: bool| {
            let should_emit = if force {
                true
            } else if let Ok(mut last) = last_emit.lock() {
                if last.elapsed() >= Duration::from_millis(80) {
                    *last = Instant::now();
                    true
                } else {
                    false
                }
            } else {
                false
            };

            if should_emit {
                let _ = app.emit(
                    "folder-focal-scan-progress",
                    FolderFocalScanProgress {
                        scan_id: scan_id.clone(),
                        dir_path: dir_path.clone(),
                        phase: phase.to_string(),
                        processed,
                        total,
                        folders_scanned,
                    },
                );
            }
        };

        emit_progress("discovering", 0, 0, 0, true);

        let discovery = image_processor::collect_recursive_photo_groups(
            &root_path,
            &cancel_flag,
            |folders, found| {
                emit_progress("discovering", 0, found, folders, false);
            },
        )?;

        if discovery.cancelled {
            return Ok(FolderFocalScanResult {
                dir_path,
                total_photos: 0,
                direct_photo_count: discovery.direct_photo_count,
                folder_count: discovery.folder_count,
                failed_files: 0,
                min_date: None,
                max_date: None,
                records: Vec::new(),
                cancelled: true,
            });
        }

        let total = discovery.primary_paths.len();
        let folder_count = discovery.folder_count;
        emit_progress("scanning", 0, total, folder_count, true);

        type AggKey = (
            Option<u16>,
            Option<u32>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<u16>,
        );

        struct FoldState {
            counts: HashMap<AggKey, u32>,
            failed: usize,
            min_date: Option<String>,
            max_date: Option<String>,
        }

        impl FoldState {
            fn new() -> Self {
                Self {
                    counts: HashMap::new(),
                    failed: 0,
                    min_date: None,
                    max_date: None,
                }
            }

            fn merge(mut self, other: Self) -> Self {
                for (k, v) in other.counts {
                    *self.counts.entry(k).or_insert(0) += v;
                }
                self.failed += other.failed;
                if let Some(d) = other.min_date {
                    if self.min_date.as_ref().map_or(true, |cur| d < *cur) {
                        self.min_date = Some(d);
                    }
                }
                if let Some(d) = other.max_date {
                    if self.max_date.as_ref().map_or(true, |cur| d > *cur) {
                        self.max_date = Some(d);
                    }
                }
                self
            }
        }

        let processed = AtomicUsize::new(0);

        let aggregated = discovery
            .primary_paths
            .par_iter()
            .fold(FoldState::new, |mut acc, path| {
                if cancel_flag.load(Ordering::Relaxed) {
                    return acc;
                }

                match exif_service::read_exif_for_stats(path) {
                    Ok(info) => {
                        if let Some(ref dt) = info.datetime {
                            if let Some(date) = extract_iso_date(dt) {
                                if acc.min_date.as_ref().map_or(true, |cur| date < *cur) {
                                    acc.min_date = Some(date.clone());
                                }
                                if acc.max_date.as_ref().map_or(true, |cur| date > *cur) {
                                    acc.max_date = Some(date);
                                }
                            }
                        }

                        let fl_x10 = info
                            .focal_length
                            .filter(|v| v.is_finite() && *v > 0.0)
                            .map(|v| (v * 10.0).round() as u32);
                        let crop_x100 = info
                            .focal_plane_crop_factor
                            .filter(|v| v.is_finite() && *v > 0.0)
                            .map(|v| (v * 100.0).round() as u16);

                        let key: AggKey = (
                            info.focal_length_35mm,
                            fl_x10,
                            info.film_format,
                            info.film_stock,
                            info.camera_make,
                            info.camera_model,
                            crop_x100,
                        );
                        *acc.counts.entry(key).or_insert(0) += 1;
                    }
                    Err(_) => {
                        acc.failed += 1;
                        let key: AggKey = (None, None, None, None, None, None, None);
                        *acc.counts.entry(key).or_insert(0) += 1;
                    }
                }

                let done = processed.fetch_add(1, Ordering::Relaxed) + 1;
                if done % 32 == 0 || done == total {
                    emit_progress("scanning", done, total, folder_count, done == total);
                }

                acc
            })
            .reduce(FoldState::new, FoldState::merge);

        if cancel_flag.load(Ordering::Relaxed) {
            return Ok(FolderFocalScanResult {
                dir_path,
                total_photos: 0,
                direct_photo_count: discovery.direct_photo_count,
                folder_count,
                failed_files: 0,
                min_date: None,
                max_date: None,
                records: Vec::new(),
                cancelled: true,
            });
        }

        let records: Vec<FocalStatRecord> = aggregated
            .counts
            .into_iter()
            .map(
                |((fl35, fl_x10, film_format, film_stock, camera_make, camera_model, crop_x100), count)| {
                    FocalStatRecord {
                        focal_length_35mm: fl35,
                        focal_length: fl_x10.map(|v| v as f32 / 10.0),
                        film_format,
                        film_stock,
                        camera_make,
                        camera_model,
                        focal_plane_crop_factor: crop_x100.map(|v| v as f32 / 100.0),
                        count,
                    }
                },
            )
            .collect();

        Ok(FolderFocalScanResult {
            dir_path,
            total_photos: total,
            direct_photo_count: discovery.direct_photo_count,
            folder_count,
            failed_files: aggregated.failed,
            min_date: aggregated.min_date,
            max_date: aggregated.max_date,
            records,
            cancelled: false,
        })
    })
    .await
    .map_err(|e| AppError::General(format!("scan_folder_focal_stats task failed: {}", e)))?;

    if let Ok(mut map) = ACTIVE_FOCAL_SCANS.lock() {
        map.remove(&scan_id_cleanup);
    }

    res
}
