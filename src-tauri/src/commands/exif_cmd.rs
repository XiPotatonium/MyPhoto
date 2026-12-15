use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rayon::prelude::*;
use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::error::AppError;
use crate::models::exif::{ExifInfo, ExifWriteRequest};
use crate::services::exif_service;

use super::{TaskProgressEvent, batch_concurrency, is_load_session_active, validate_file_path};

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
#[tauri::command]
pub async fn write_exif_fields_batch(
    app: AppHandle,
    task_id: String,
    file_paths: Vec<String>,
    fields: ExifWriteRequest,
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

        join_set.spawn(async move {
            let _permit = sem.acquire().await.unwrap();
            let display = file_name_of(&raw_path);
            let input = raw_path.clone();

            let outcome = tokio::task::spawn_blocking(move || -> Result<Option<ExifInfo>, AppError> {
                let path = validate_file_path(&input)?;
                let canonical = path.to_string_lossy().to_string();
                exif_service::write_exif_fields(&[canonical], &request)?;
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
