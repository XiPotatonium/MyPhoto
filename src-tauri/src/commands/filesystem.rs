use crate::error::AppError;
use crate::models::image::DirectoryContents;
use crate::services::image_processor;

use super::validate_dir_path;

/// 一次返回当前目录的子文件夹与图片组，并注册新加载会话让旧批量任务立即失效。
#[tauri::command]
pub async fn list_directory_contents(
    dir_path: String,
    session_id: String,
) -> Result<DirectoryContents, AppError> {
    super::begin_load_session(&session_id);
    let path = validate_dir_path(&dir_path)?;
    tokio::task::spawn_blocking(move || image_processor::list_directory_contents(&path))
        .await
        .map_err(|e| AppError::General(format!("Task join error: {}", e)))?
        .map_err(AppError::from)
}
