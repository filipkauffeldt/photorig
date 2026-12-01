//! On-disk cache of upright, downscaled previews.
//!
//! Entries are keyed by the source file's path, size and modification time, so an edited or
//! replaced file simply misses. Writes go through a temporary file and a rename, which makes
//! the cache safe to share between worker threads (and between processes).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    NefFile, Result, RgbaImage, SCREEN_EDGE, THUMBNAIL_EDGE, decode_jpeg, encode_jpeg,
    resize_to_fit,
};

/// Bump when the stored pixels would come out differently.
const VERSION: &str = "v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheLevel {
    /// Grid thumbnails, longest edge [`THUMBNAIL_EDGE`].
    Thumbnail,
    /// Fit-to-screen previews, longest edge [`SCREEN_EDGE`].
    Screen,
}

impl CacheLevel {
    pub fn long_edge(self) -> u32 {
        match self {
            Self::Thumbnail => THUMBNAIL_EDGE,
            Self::Screen => SCREEN_EDGE,
        }
    }

    fn quality(self) -> u8 {
        match self {
            Self::Thumbnail => 82,
            Self::Screen => 90,
        }
    }
}

/// Identifies one version of one source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(u128);

impl CacheKey {
    /// For callers that already know the file's size and modification time.
    pub fn new(path: &Path, size: u64, modified: SystemTime) -> Self {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let modified = modified
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        // FNV-1a: stable across runs and Rust versions, which std's hasher does not promise.
        let mut hash: u128 = 0x6c62272e07bb014262b821756295c58d;
        let parts: [&[u8]; 4] = [
            path.as_os_str().as_encoded_bytes(),
            &[0],
            &size.to_le_bytes(),
            &modified.to_le_bytes(),
        ];
        for byte in parts.into_iter().flatten() {
            hash ^= u128::from(*byte);
            hash = hash.wrapping_mul(0x0000000001000000000000000000013b);
        }
        Self(hash)
    }

    pub fn for_file(path: &Path) -> Result<Self> {
        let meta = fs::metadata(path)?;
        Ok(Self::new(path, meta.len(), meta.modified()?))
    }
}

#[derive(Debug, Clone)]
pub struct PreviewCache {
    root: PathBuf,
}

impl PreviewCache {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Under the platform cache directory (`~/.cache`, `~/Library/Caches`, `%LOCALAPPDATA%`).
    pub fn in_user_cache_dir() -> Option<Self> {
        dirs::cache_dir().map(|dir| Self::new(dir.join("culling-experiment").join("previews")))
    }

    fn path(&self, key: &CacheKey, level: CacheLevel) -> PathBuf {
        let hex = format!("{:032x}", key.0);
        self.root
            .join(VERSION)
            .join(&hex[..2])
            .join(format!("{hex}-{}.jpg", level.long_edge()))
    }

    /// The cached JPEG, already upright.
    pub fn get(&self, key: &CacheKey, level: CacheLevel) -> Option<Vec<u8>> {
        fs::read(self.path(key, level)).ok()
    }

    pub fn contains(&self, key: &CacheKey, level: CacheLevel) -> bool {
        self.path(key, level).is_file()
    }

    /// Store an upright image, shrinking it to the level's size first if needed.
    pub fn put(&self, key: &CacheKey, level: CacheLevel, img: &RgbaImage) -> Result<()> {
        let jpeg = if img.width.max(img.height) > level.long_edge() {
            let small = resize_to_fit(img.clone(), level.long_edge())?;
            encode_jpeg(&small, level.quality())?
        } else {
            encode_jpeg(img, level.quality())?
        };
        self.write(&self.path(key, level), &jpeg)?;
        Ok(())
    }

    fn write(&self, path: &Path, data: &[u8]) -> io::Result<()> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = path.parent().expect("cache entries live in a directory");
        fs::create_dir_all(dir)?;
        let temp = dir.join(format!(
            ".{}-{}.tmp",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = fs::write(&temp, data).and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    /// The preview of a NEF at this level: from the cache when possible, otherwise rendered
    /// from the file and stored. A cache that cannot be written only costs speed.
    pub fn load_or_render(&self, nef: &Path, level: CacheLevel) -> Result<RgbaImage> {
        let key = CacheKey::for_file(nef)?;
        if let Some(jpeg) = self.get(&key, level)
            && let Ok(img) = decode_jpeg(&jpeg, None)
        {
            return Ok(img);
        }
        let img = NefFile::open(nef)?.render(level.long_edge())?;
        let _ = self.put(&key, level, &img);
        Ok(img)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn solid(width: u32, height: u32) -> RgbaImage {
        RgbaImage {
            width,
            height,
            pixels: [200, 100, 50, 255].repeat((width * height) as usize),
        }
    }

    #[test]
    fn key_changes_with_path_size_and_mtime() {
        let t = UNIX_EPOCH + Duration::from_secs(1000);
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, t);
        assert_eq!(key, CacheKey::new(Path::new("/a/x.NEF"), 10, t));
        assert_ne!(key, CacheKey::new(Path::new("/a/y.NEF"), 10, t));
        assert_ne!(key, CacheKey::new(Path::new("/a/x.NEF"), 11, t));
        let later = t + Duration::from_nanos(100);
        assert_ne!(key, CacheKey::new(Path::new("/a/x.NEF"), 10, later));
    }

    #[test]
    fn put_then_get_per_level() {
        let dir = tempfile::tempdir().unwrap();
        let cache = PreviewCache::new(dir.path());
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, UNIX_EPOCH);
        assert!(cache.get(&key, CacheLevel::Thumbnail).is_none());

        cache
            .put(&key, CacheLevel::Thumbnail, &solid(640, 424))
            .unwrap();
        assert!(cache.contains(&key, CacheLevel::Thumbnail));
        assert!(!cache.contains(&key, CacheLevel::Screen));
        let jpeg = cache.get(&key, CacheLevel::Thumbnail).unwrap();
        let img = decode_jpeg(&jpeg, None).unwrap();
        assert_eq!((img.width, img.height), (320, 212));
    }

    #[test]
    fn concurrent_writers_leave_one_complete_entry() {
        let dir = tempfile::tempdir().unwrap();
        let cache = PreviewCache::new(dir.path());
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, UNIX_EPOCH);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    cache
                        .put(&key, CacheLevel::Thumbnail, &solid(320, 212))
                        .unwrap()
                });
            }
        });
        let entry = cache.path(&key, CacheLevel::Thumbnail);
        assert_eq!(fs::read_dir(entry.parent().unwrap()).unwrap().count(), 1);
        assert!(decode_jpeg(&fs::read(entry).unwrap(), None).is_ok());
    }
}
