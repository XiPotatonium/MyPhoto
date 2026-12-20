//! 图像非破坏编辑参数持久化与导出命令。

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tauri::{AppHandle, Emitter};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use super::{TaskProgressEvent, batch_concurrency, validate_file_path};
use crate::error::AppError;
use crate::models::edit::{EditParams, ExportRequest, ExportResult};
use crate::services::{edit_source_service, edit_store, export_service};

fn file_name_of(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

/// 读取指定文件在目录 `.myphoto/edits.json` 中保存的编辑参数。
#[tauri::command]
pub async fn get_edit_params(file_path: String) -> Result<Option<EditParams>, AppError> {
    tokio::task::spawn_blocking(move || {
        let path = validate_file_path(&file_path)?;
        edit_store::get_edit_params(&path)
    })
    .await
    .map_err(|e| AppError::General(format!("get_edit_params task failed: {}", e)))?
}

/// 保存指定文件的编辑参数到目录 `.myphoto/edits.json`。
/// 返回 `true` 表示当前为已编辑状态，`false` 表示已恢复默认并清理记录。
#[tauri::command]
pub async fn save_edit_params(
    file_path: String,
    params: EditParams,
    source_is_hdr: bool,
) -> Result<bool, AppError> {
    tokio::task::spawn_blocking(move || {
        let path = validate_file_path(&file_path)?;
        edit_store::save_edit_params(&path, &params, source_is_hdr)
    })
    .await
    .map_err(|e| AppError::General(format!("save_edit_params task failed: {}", e)))?
}

/// 删除指定文件在 `.myphoto/edits.json` 中的编辑参数。
#[tauri::command]
pub async fn reset_edit_params(file_path: String) -> Result<(), AppError> {
    tokio::task::spawn_blocking(move || {
        let path = validate_file_path(&file_path)?;
        edit_store::delete_edit_params(&path)
    })
    .await
    .map_err(|e| AppError::General(format!("reset_edit_params task failed: {}", e)))?
}

/// 后台单槽静默预热指定文件的编辑预览包（`editsrc://` 内存 LRU 缓存），不阻塞前台交互。
#[tauri::command]
pub fn prewarm_edit_source(file_path: String, max_dim: Option<u32>) -> Result<(), AppError> {
    let path = validate_file_path(&file_path)?;
    let dim = max_dim.unwrap_or(edit_source_service::DEFAULT_EDIT_PREVIEW_MAX_DIM);
    edit_source_service::schedule_prewarm_edit_preview(path, dim);
    Ok(())
}

/// 单张全尺寸 wgpu 导出（Ultra HDR JPG / 标准 JPG / 16-bit TIFF）。
#[tauri::command]
pub async fn export_edited_image(request: ExportRequest) -> Result<ExportResult, AppError> {
    tokio::task::spawn_blocking(move || {
        let validated = validate_file_path(&request.source_path)?;
        let mut req = request;
        req.source_path = validated.to_string_lossy().to_string();
        export_service::export_single_image(&req)
    })
    .await
    .map_err(|e| AppError::General(format!("export_edited_image task failed: {}", e)))?
}

/// 批量全尺寸 wgpu 导出，实时推送 `task-progress`（kind = "export"）事件给进度浮层。
#[tauri::command]
pub async fn export_edited_batch(
    app: AppHandle,
    task_id: String,
    requests: Vec<ExportRequest>,
) -> Result<Vec<ExportResult>, AppError> {
    let total = requests.len();
    if total == 0 {
        return Ok(Vec::new());
    }

    let processed = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicUsize::new(0));
    // GPU 单设备串行提交即可饱和显存带宽，限制并发为 2（解码与 GPU 流水线重叠）
    let concurrency = batch_concurrency(total).min(2);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut join_set = JoinSet::new();

    for (index, req) in requests.into_iter().enumerate() {
        let app = app.clone();
        let task_id = task_id.clone();
        let processed = Arc::clone(&processed);
        let failed = Arc::clone(&failed);
        let sem = Arc::clone(&semaphore);

        join_set.spawn(async move {
            let _permit = sem.acquire().await.unwrap();
            let display = file_name_of(&req.source_path);
            let src_clone = req.source_path.clone();

            let outcome = tokio::task::spawn_blocking(move || -> Result<ExportResult, AppError> {
                let validated = validate_file_path(&req.source_path)?;
                let mut fixed = req;
                fixed.source_path = validated.to_string_lossy().to_string();
                export_service::export_single_image(&fixed)
            })
            .await;

            let result = match outcome {
                Ok(Ok(res)) => res,
                Ok(Err(e)) => {
                    failed.fetch_add(1, Ordering::Relaxed);
                    ExportResult {
                        source_path: src_clone,
                        output_path: None,
                        width: 0,
                        height: 0,
                        success: false,
                        error: Some(e.to_string()),
                    }
                }
                Err(e) => {
                    failed.fetch_add(1, Ordering::Relaxed);
                    ExportResult {
                        source_path: src_clone,
                        output_path: None,
                        width: 0,
                        height: 0,
                        success: false,
                        error: Some(format!("导出任务异常终止: {}", e)),
                    }
                }
            };

            let done = processed.fetch_add(1, Ordering::Relaxed) + 1;
            let fail_count = failed.load(Ordering::Relaxed);
            let _ = app.emit(
                "task-progress",
                TaskProgressEvent {
                    task_id,
                    kind: "export".to_string(),
                    processed: done,
                    total,
                    current: Some(display),
                    failed: fail_count,
                },
            );

            (index, result)
        });
    }

    let mut indexed: Vec<(usize, ExportResult)> = Vec::with_capacity(total);
    while let Some(joined) = join_set.join_next().await {
        if let Ok(pair) = joined {
            indexed.push(pair);
        }
    }
    indexed.sort_by_key(|(idx, _)| *idx);
    Ok(indexed.into_iter().map(|(_, r)| r).collect())
}
