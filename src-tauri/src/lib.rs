mod commands;
mod error;
mod models;
mod protocols;
mod services;

use tauri::Manager;

// 0.3.3：原生菜单栏已整体移除，顶栏工具栏与自定义标题栏由前端承担。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("myphoto_lib=info"),
    )
    .try_init();

    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if let Ok(cache_dir) = app.path().app_cache_dir() {
                services::image_cache::thumbnail_cache()
                    .init_disk_dir(cache_dir.join("thumbnails"));
            }
            Ok(())
        });

    protocols::register_media_protocols(builder)
        .invoke_handler(tauri::generate_handler![
            commands::filesystem::list_directory_contents,
            commands::exif_cmd::read_exif,
            commands::exif_cmd::read_exif_batch,
            commands::exif_cmd::write_rating,
            commands::exif_cmd::write_exif_fields_batch,
            commands::exif_cmd::scan_folder_focal_stats,
            commands::exif_cmd::cancel_folder_focal_scan,
            commands::hdr_cmd::plan_hdr_conversion,
            commands::hdr_cmd::convert_hdr_batch,
            commands::trash_cmd::move_to_trash,
            commands::edit_cmd::get_edit_params,
            commands::edit_cmd::save_edit_params,
            commands::edit_cmd::reset_edit_params,
            commands::edit_cmd::prewarm_edit_source,
            commands::edit_cmd::export_edited_image,
            commands::edit_cmd::export_edited_batch,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
