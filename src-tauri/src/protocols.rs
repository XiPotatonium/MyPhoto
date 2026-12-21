//! 自定义媒体协议（`thumb://` 与 `photo://`）。
//!
//! 取代旧版 Base64 + IPC Event 广播与 ArrayBuffer Blob 拷贝：
//! - 前端 `<img :src="convertFileSrc(path, 'thumb')">` 直接走 WebView 原生异步二进制管线；
//! - 浏览器自动按视口优先级调度请求并取消离屏请求；
//! - 后端仅放行受支持的图片扩展名，避免协议被用于读取任意系统文件。

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use tauri::http::{Response, StatusCode, header};
use tokio::sync::Semaphore;

use crate::services::edit_source_service::{self, DEFAULT_EDIT_PREVIEW_MAX_DIM};
use crate::services::thumbnail_service::{self, DEFAULT_THUMBNAIL_SIZE};

const ALLOWED_IMAGE_EXTS: &[&str] = &[
    "jpg", "jpeg", "png", "raf", "tif", "tiff", "bmp", "dng", "fff", "3f",
];

/// 限制缩略图并发生成数，避免前端首屏同时请求上百张图造成线程/IO 过载。
static THUMB_SEMAPHORE: LazyLock<Semaphore> = LazyLock::new(|| {
    let permits = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(4, 12);
    Semaphore::new(permits)
});

pub fn register_media_protocols(
    builder: tauri::Builder<tauri::Wry>,
) -> tauri::Builder<tauri::Wry> {
    builder
        .register_asynchronous_uri_scheme_protocol("thumb", |_ctx, request, responder| {
            let uri_path = request.uri().path().to_string();
            let query = request.uri().query().map(|q| q.to_string());

            tauri::async_runtime::spawn(async move {
                let response = handle_thumb_request(&uri_path, query.as_deref()).await;
                responder.respond(response);
            });
        })
        .register_asynchronous_uri_scheme_protocol("photo", |_ctx, request, responder| {
            let uri_path = request.uri().path().to_string();

            tauri::async_runtime::spawn(async move {
                let response = handle_photo_request(&uri_path).await;
                responder.respond(response);
            });
        })
        .register_asynchronous_uri_scheme_protocol("editsrc", |_ctx, request, responder| {
            let uri_path = request.uri().path().to_string();
            let query = request.uri().query().map(|q| q.to_string());

            tauri::async_runtime::spawn(async move {
                let response = handle_editsrc_request(&uri_path, query.as_deref()).await;
                responder.respond(response);
            });
        })
}

async fn handle_thumb_request(uri_path: &str, query: Option<&str>) -> Response<Vec<u8>> {
    let path = match decode_and_validate_image_path(uri_path).await {
        Ok(p) => p,
        Err((status, msg)) => return error_response(status, msg),
    };

    let size = query
        .and_then(|q| parse_query_u32(q, "size"))
        .unwrap_or(DEFAULT_THUMBNAIL_SIZE);

    let Ok(_permit) = THUMB_SEMAPHORE.acquire().await else {
        return error_response(StatusCode::INTERNAL_SERVER_ERROR, "Semaphore closed");
    };

    match thumbnail_service::generate_thumbnail_bytes(&path, size).await {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, "private, max-age=86400")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes.as_ref().clone())
            .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "Response build error")),
        Err(e) => {
            log::warn!("[thumb://] failed for {}: {}", path.display(), e);
            error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
    }
}

async fn handle_photo_request(uri_path: &str) -> Response<Vec<u8>> {
    let path = match decode_and_validate_image_path(uri_path).await {
        Ok(p) => p,
        Err((status, msg)) => return error_response(status, msg),
    };

    match thumbnail_service::read_photo_bytes(&path).await {
        Ok((bytes, mime)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, max-age=3600")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes.as_ref().clone())
            .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "Response build error")),
        Err(e) => {
            log::warn!("[photo://] failed for {}: {}", path.display(), e);
            error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
    }
}

async fn handle_editsrc_request(uri_path: &str, query: Option<&str>) -> Response<Vec<u8>> {
    let path = match decode_and_validate_image_path(uri_path).await {
        Ok(p) => p,
        Err((status, msg)) => return error_response(status, msg),
    };

    let max_dim = query
        .and_then(|q| parse_query_u32(q, "max"))
        .unwrap_or(DEFAULT_EDIT_PREVIEW_MAX_DIM);
    let allow_compressed = query
        .and_then(|q| parse_query_u32(q, "fast"))
        .map(|v| v != 0)
        .unwrap_or(false);

    match edit_source_service::load_edit_source_payload(&path, max_dim, allow_compressed).await {
        Ok(edit_source_service::EditSourcePayload::Compressed { bytes, mime }) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CACHE_CONTROL, "private, max-age=3600")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes)
            .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "Response build error")),
        Ok(edit_source_service::EditSourcePayload::Mpes(bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CACHE_CONTROL, "no-store")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(bytes.as_ref().clone())
            .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "Response build error")),
        Err(e) => {
            log::warn!("[editsrc://] failed for {}: {}", path.display(), e);
            error_response(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string())
        }
    }
}

fn error_response(status: StatusCode, msg: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(msg.as_bytes().to_vec())
        .unwrap()
}

fn parse_query_u32(query: &str, key: &str) -> Option<u32> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return v.parse::<u32>().ok();
            }
        }
    }
    None
}

fn is_allowed_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| ALLOWED_IMAGE_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// 将 Tauri `convertFileSrc` 产出的 URI path 解码回本地路径并异步校验文件合法性。
async fn decode_and_validate_image_path(
    uri_path: &str,
) -> Result<PathBuf, (StatusCode, &'static str)> {
    let trimmed = uri_path.strip_prefix('/').unwrap_or(uri_path);
    #[cfg_attr(windows, allow(unused_mut))]
    let mut decoded =
        percent_decode_utf8(trimmed).map_err(|_| (StatusCode::BAD_REQUEST, "Invalid UTF-8 path"))?;
    if decoded.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Empty path"));
    }

    #[cfg(not(windows))]
    if !decoded.starts_with('/') {
        decoded.insert(0, '/');
    }

    let path = PathBuf::from(&decoded);
    if !is_allowed_image_ext(&path) {
        return Err((StatusCode::FORBIDDEN, "Unsupported file type"));
    }
    let is_file = tokio::fs::metadata(&path)
        .await
        .map(|m| m.is_file())
        .unwrap_or(false);
    if !is_file {
        return Err((StatusCode::NOT_FOUND, "File not found"));
    }
    Ok(path)
}

/// RFC 3986 百分号解码（支持中文、空格、#、?、Windows 盘符冒号与反斜杠）。
fn percent_decode_utf8(input: &str) -> Result<String, ()> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = hex_val(bytes[i + 1]).ok_or(())?;
            let lo = hex_val(bytes[i + 2]).ok_or(())?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_percent_decode_windows_and_unicode() {
        // 模拟 Tauri convertFileSrc 在 Windows 下生成的路径：/E%3A%5C%E7%85%A7%E7%89%87%5CIMG%2001.jpg
        let encoded = "E%3A%5C%E7%85%A7%E7%89%87%5CIMG%2001.jpg";
        let decoded = percent_decode_utf8(encoded).unwrap();
        assert_eq!(decoded, r"E:\照片\IMG 01.jpg");

        // 模拟 POSIX 路径：/%2FUsers%2Falice%2Fphoto%201.jpg -> strip '/' -> %2FUsers...
        let posix = "%2FUsers%2Falice%2Fphoto%201.jpg";
        assert_eq!(percent_decode_utf8(posix).unwrap(), "/Users/alice/photo 1.jpg");
    }

    #[test]
    fn test_parse_query_u32() {
        assert_eq!(parse_query_u32("size=380&v=12345", "size"), Some(380));
        assert_eq!(parse_query_u32("v=12345", "size"), None);
    }
}
