use std::collections::HashMap;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use lru::LruCache;
use tokio::sync::broadcast;

/// 缩略图内存缓存上限（64 MB，约可常驻 3000~5000 张 JPEG 缩略图）
const THUMB_RAM_BUDGET_BYTES: usize = 64 * 1024 * 1024;
/// 大图预览（仅 RAW/TIF/BMP 解码后 JPEG）内存缓存上限（96 MB）
const PHOTO_RAM_BUDGET_BYTES: usize = 96 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbCacheKey {
    pub path: PathBuf,
    pub file_len: u64,
    pub mtime_secs: u64,
    pub mtime_nanos: u32,
    pub max_size: u32,
}

impl ThumbCacheKey {
    pub fn from_file(path: &Path, max_size: u32) -> Result<Self, crate::error::AppError> {
        let meta = std::fs::metadata(path)?;
        let (mtime_secs, mtime_nanos) = system_time_parts(meta.modified().ok());
        Ok(Self {
            path: path.to_path_buf(),
            file_len: meta.len(),
            mtime_secs,
            mtime_nanos,
            max_size,
        })
    }

    /// 跨进程/跨版本稳定的 128-bit FNV-1a 哈希，用作磁盘缓存文件名。
    pub fn disk_hash_hex(&self) -> String {
        const FNV_OFFSET_1: u64 = 0xcbf29ce484222325;
        const FNV_PRIME_1: u64 = 0x100000001b3;
        const FNV_OFFSET_2: u64 = 0x84222325cbf29ce4;
        const FNV_PRIME_2: u64 = 0x100000001b3;

        let mut h1 = FNV_OFFSET_1;
        let mut h2 = FNV_OFFSET_2;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h1 ^= b as u64;
                h1 = h1.wrapping_mul(FNV_PRIME_1);
                h2 = h2.wrapping_mul(FNV_PRIME_2);
                h2 ^= b as u64;
            }
        };

        feed(b"myphoto-thumb-v1|");
        feed(self.path.to_string_lossy().as_bytes());
        feed(&self.file_len.to_le_bytes());
        feed(&self.mtime_secs.to_le_bytes());
        feed(&self.mtime_nanos.to_le_bytes());
        feed(&self.max_size.to_le_bytes());

        format!("{:016x}{:016x}", h1, h2)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PhotoCacheKey {
    pub path: PathBuf,
    pub file_len: u64,
    pub mtime_secs: u64,
    pub mtime_nanos: u32,
}

impl PhotoCacheKey {
    pub fn from_file(path: &Path) -> Result<Self, crate::error::AppError> {
        let meta = std::fs::metadata(path)?;
        let (mtime_secs, mtime_nanos) = system_time_parts(meta.modified().ok());
        Ok(Self {
            path: path.to_path_buf(),
            file_len: meta.len(),
            mtime_secs,
            mtime_nanos,
        })
    }
}

fn system_time_parts(time: Option<SystemTime>) -> (u64, u32) {
    match time.and_then(|t| t.duration_since(UNIX_EPOCH).ok()) {
        Some(dur) => (dur.as_secs(), dur.subsec_nanos()),
        None => (0, 0),
    }
}

struct ByteLruInner<K: Eq + Hash> {
    map: LruCache<K, Arc<Vec<u8>>>,
    total_bytes: usize,
}

/// 按字节上限淘汰的同步 LRU 缓存（锁粒度极短，绝不跨越 I/O 持有）。
struct ByteBoundedCache<K: Eq + Hash> {
    inner: Mutex<ByteLruInner<K>>,
    max_bytes: usize,
}

impl<K: Eq + Hash> ByteBoundedCache<K> {
    fn new(max_bytes: usize) -> Self {
        Self {
            inner: Mutex::new(ByteLruInner {
                map: LruCache::unbounded(),
                total_bytes: 0,
            }),
            max_bytes,
        }
    }

    fn get(&self, key: &K) -> Option<Arc<Vec<u8>>> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.map.get(key).cloned()
    }

    fn insert(&self, key: K, value: Arc<Vec<u8>>) {
        let entry_len = value.len();
        if entry_len > self.max_bytes {
            return;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = guard.map.put(key, value) {
            guard.total_bytes = guard.total_bytes.saturating_sub(prev.len());
        }
        guard.total_bytes += entry_len;
        while guard.total_bytes > self.max_bytes {
            if let Some((_, evicted)) = guard.map.pop_lru() {
                guard.total_bytes = guard.total_bytes.saturating_sub(evicted.len());
            } else {
                break;
            }
        }
    }
}

/// 二级缩略图缓存：L1 字节受限内存 LRU + L2 持久化磁盘缓存 + in-flight 请求去重。
pub struct ThumbnailCache {
    ram: ByteBoundedCache<ThumbCacheKey>,
    disk_dir: OnceLock<PathBuf>,
    in_flight: tokio::sync::Mutex<HashMap<ThumbCacheKey, broadcast::Sender<Result<Arc<Vec<u8>>, String>>>>,
}

impl ThumbnailCache {
    fn new(ram_budget: usize) -> Self {
        Self {
            ram: ByteBoundedCache::new(ram_budget),
            disk_dir: OnceLock::new(),
            in_flight: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    /// 在应用启动时设置磁盘缩略图缓存根目录（由 Tauri `app_cache_dir()` 提供）。
    pub fn init_disk_dir(&self, dir: PathBuf) {
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = self.disk_dir.set(dir);
        }
    }

    fn disk_path_for(&self, key: &ThumbCacheKey) -> Option<PathBuf> {
        let base = self.disk_dir.get()?;
        let hash = key.disk_hash_hex();
        // 按前两位分 256 个子目录，避免单目录文件过多导致 NTFS 变慢
        Some(base.join(&hash[..2]).join(format!("{}.jpg", hash)))
    }

    pub async fn get_or_generate<F>(
        &self,
        key: ThumbCacheKey,
        generator: F,
    ) -> Result<Arc<Vec<u8>>, crate::error::AppError>
    where
        F: FnOnce() -> Result<Vec<u8>, crate::error::AppError> + Send + 'static,
    {
        // 1. L1 内存命中
        if let Some(bytes) = self.ram.get(&key) {
            return Ok(bytes);
        }

        // 2. L2 磁盘命中
        let disk_path = self.disk_path_for(&key);
        if let Some(ref path) = disk_path {
            if let Ok(bytes) = tokio::fs::read(path).await {
                if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
                    let arc = Arc::new(bytes);
                    self.ram.insert(key, arc.clone());
                    return Ok(arc);
                }
            }
        }

        // 3. in-flight 去重
        let tx = {
            let mut map = self.in_flight.lock().await;
            if let Some(existing_tx) = map.get(&key) {
                let mut rx = existing_tx.subscribe();
                drop(map);
                return match rx.recv().await {
                    Ok(Ok(bytes)) => Ok(bytes),
                    Ok(Err(msg)) => Err(crate::error::AppError::General(msg)),
                    Err(_) => Err(crate::error::AppError::General(
                        "In-flight thumbnail generation cancelled".into(),
                    )),
                };
            }
            let (tx, _rx) = broadcast::channel(1);
            map.insert(key.clone(), tx.clone());
            tx
        };

        // 4. 在阻塞线程池生成缩略图
        let gen_result = tokio::task::spawn_blocking(generator)
            .await
            .map_err(|e| crate::error::AppError::General(format!("Task join error: {}", e)))?;

        match gen_result {
            Ok(bytes) => {
                let arc = Arc::new(bytes);
                self.ram.insert(key.clone(), arc.clone());

                let _ = tx.send(Ok(arc.clone()));
                {
                    let mut map = self.in_flight.lock().await;
                    map.remove(&key);
                }

                // 异步落盘 L2（不阻塞当前缩略图响应）
                if let Some(path) = disk_path {
                    let data = arc.clone();
                    tokio::spawn(async move {
                        if let Some(parent) = path.parent() {
                            let _ = tokio::fs::create_dir_all(parent).await;
                        }
                        let tmp = path.with_extension("tmp");
                        if tokio::fs::write(&tmp, data.as_slice()).await.is_ok() {
                            let _ = tokio::fs::rename(&tmp, &path).await;
                        }
                    });
                }

                Ok(arc)
            }
            Err(err) => {
                let _ = tx.send(Err(err.to_string()));
                {
                    let mut map = self.in_flight.lock().await;
                    map.remove(&key);
                }
                Err(err)
            }
        }
    }
}

/// RAW/TIF/BMP 大图预览 JPEG 缓存（仅缓存编码后的 JPEG 字节，内存占用降低约 30 倍）。
pub struct PhotoPreviewCache {
    ram: ByteBoundedCache<PhotoCacheKey>,
    in_flight: tokio::sync::Mutex<HashMap<PhotoCacheKey, broadcast::Sender<Result<Arc<Vec<u8>>, String>>>>,
}

impl PhotoPreviewCache {
    fn new(ram_budget: usize) -> Self {
        Self {
            ram: ByteBoundedCache::new(ram_budget),
            in_flight: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    pub async fn get_or_generate<F>(
        &self,
        key: PhotoCacheKey,
        generator: F,
    ) -> Result<Arc<Vec<u8>>, crate::error::AppError>
    where
        F: FnOnce() -> Result<Vec<u8>, crate::error::AppError> + Send + 'static,
    {
        if let Some(bytes) = self.ram.get(&key) {
            return Ok(bytes);
        }

        let tx = {
            let mut map = self.in_flight.lock().await;
            if let Some(existing_tx) = map.get(&key) {
                let mut rx = existing_tx.subscribe();
                drop(map);
                return match rx.recv().await {
                    Ok(Ok(bytes)) => Ok(bytes),
                    Ok(Err(msg)) => Err(crate::error::AppError::General(msg)),
                    Err(_) => Err(crate::error::AppError::General(
                        "In-flight photo decode cancelled".into(),
                    )),
                };
            }
            let (tx, _rx) = broadcast::channel(1);
            map.insert(key.clone(), tx.clone());
            tx
        };

        let gen_result = tokio::task::spawn_blocking(generator)
            .await
            .map_err(|e| crate::error::AppError::General(format!("Task join error: {}", e)))?;

        match gen_result {
            Ok(bytes) => {
                let arc = Arc::new(bytes);
                self.ram.insert(key.clone(), arc.clone());
                let _ = tx.send(Ok(arc.clone()));
                {
                    let mut map = self.in_flight.lock().await;
                    map.remove(&key);
                }
                Ok(arc)
            }
            Err(err) => {
                let _ = tx.send(Err(err.to_string()));
                {
                    let mut map = self.in_flight.lock().await;
                    map.remove(&key);
                }
                Err(err)
            }
        }
    }
}

static THUMBNAIL_CACHE: LazyLock<ThumbnailCache> =
    LazyLock::new(|| ThumbnailCache::new(THUMB_RAM_BUDGET_BYTES));

static PHOTO_PREVIEW_CACHE: LazyLock<PhotoPreviewCache> =
    LazyLock::new(|| PhotoPreviewCache::new(PHOTO_RAM_BUDGET_BYTES));

pub fn thumbnail_cache() -> &'static ThumbnailCache {
    &THUMBNAIL_CACHE
}

pub fn photo_preview_cache() -> &'static PhotoPreviewCache {
    &PHOTO_PREVIEW_CACHE
}
