use crate::error::AppError;

use super::validate_file_path;

/// 异步将一批文件移入系统回收站（单次批量系统调用，不阻塞主线程）。
#[tauri::command]
pub async fn move_to_trash(paths: Vec<String>) -> Result<(), AppError> {
    if paths.is_empty() {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || {
        let mut canonical_paths = Vec::with_capacity(paths.len());
        for path_str in &paths {
            canonical_paths.push(validate_file_path(path_str)?);
        }
        trash::delete_all(&canonical_paths).map_err(|e| AppError::Trash(e.to_string()))?;
        Ok(())
    })
    .await
    .map_err(|e| AppError::General(format!("move_to_trash task failed: {}", e)))?
}
