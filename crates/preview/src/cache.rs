use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use photorig_core::Channel;

use crate::{
    RawFile, Result, RgbaImage, SCREEN_EDGE, THUMBNAIL_EDGE, decode_jpeg, encode_jpeg,
    resize_to_fit,
};

const CACHE_FORMAT_VERSION: &str = "v1";
const FNV_128_OFFSET_BASIS: u128 = 0x6c62272e07bb014262b821756295c58d;
const FNV_128_PRIME: u128 = 0x0000000001000000000000000000013b;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheLevel {
    Thumbnail,
    Screen,
}

impl CacheLevel {
    pub fn long_edge(self) -> u32 {
        match self {
            Self::Thumbnail => THUMBNAIL_EDGE,
            Self::Screen => SCREEN_EDGE,
        }
    }

    fn jpeg_quality(self) -> u8 {
        match self {
            Self::Thumbnail => 82,
            Self::Screen => 90,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(u128);

impl CacheKey {
    pub fn new(path: &Path, size: u64, modified: SystemTime) -> Self {
        let absolute_path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        let modified_nanoseconds = modified
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since_epoch| since_epoch.as_nanos());
        Self(release_stable_fnv1a_128(&[
            absolute_path.as_os_str().as_encoded_bytes(),
            &[0],
            &size.to_le_bytes(),
            &modified_nanoseconds.to_le_bytes(),
        ]))
    }

    pub fn for_file(path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self::new(path, metadata.len(), metadata.modified()?))
    }
}

#[derive(Debug, Clone)]
pub struct PreviewCache {
    root_directory: PathBuf,
}

impl PreviewCache {
    pub fn new(root_directory: impl Into<PathBuf>) -> Self {
        Self {
            root_directory: root_directory.into(),
        }
    }

    pub fn in_user_cache_directory() -> Option<Self> {
        dirs::cache_dir().map(|user_cache_directory| {
            let app_folder = user_cache_directory.join(Channel::CURRENT.cache_folder());
            Self::new(app_folder.join("previews"))
        })
    }

    pub fn get(&self, key: &CacheKey, level: CacheLevel) -> Option<Vec<u8>> {
        fs::read(self.entry_path(key, level)).ok()
    }

    pub fn contains(&self, key: &CacheKey, level: CacheLevel) -> bool {
        self.entry_path(key, level).is_file()
    }

    pub fn put(&self, key: &CacheKey, level: CacheLevel, upright_image: &RgbaImage) -> Result<()> {
        let jpeg = encode_at_level_size(upright_image, level)?;
        write_through_temporary_file(&self.entry_path(key, level), &jpeg)?;
        Ok(())
    }

    pub fn load_or_render(&self, raw_path: &Path, level: CacheLevel) -> Result<RgbaImage> {
        let key = CacheKey::for_file(raw_path)?;
        match self.decode_cached(&key, level) {
            Some(cached_image) => Ok(cached_image),
            None => self.render_and_store_if_possible(raw_path, &key, level),
        }
    }

    fn entry_path(&self, key: &CacheKey, level: CacheLevel) -> PathBuf {
        let key_hex = format!("{:032x}", key.0);
        self.root_directory
            .join(CACHE_FORMAT_VERSION)
            .join(&key_hex[..2])
            .join(format!("{key_hex}-{}.jpg", level.long_edge()))
    }

    fn decode_cached(&self, key: &CacheKey, level: CacheLevel) -> Option<RgbaImage> {
        let jpeg = self.get(key, level)?;
        decode_jpeg(&jpeg, None).ok()
    }

    fn render_and_store_if_possible(
        &self,
        raw_path: &Path,
        key: &CacheKey,
        level: CacheLevel,
    ) -> Result<RgbaImage> {
        let rendered_image = RawFile::open(raw_path)?.render(level.long_edge())?;
        let _ = self.put(key, level, &rendered_image);
        Ok(rendered_image)
    }
}

fn release_stable_fnv1a_128(parts: &[&[u8]]) -> u128 {
    parts
        .iter()
        .copied()
        .flatten()
        .fold(FNV_128_OFFSET_BASIS, |hash, &byte| {
            (hash ^ u128::from(byte)).wrapping_mul(FNV_128_PRIME)
        })
}

fn encode_at_level_size(image: &RgbaImage, level: CacheLevel) -> Result<Vec<u8>> {
    if image.width.max(image.height) > level.long_edge() {
        let shrunk_image = resize_to_fit(image.clone(), level.long_edge())?;
        encode_jpeg(&shrunk_image, level.jpeg_quality())
    } else {
        encode_jpeg(image, level.jpeg_quality())
    }
}

fn write_through_temporary_file(destination: &Path, contents: &[u8]) -> io::Result<()> {
    let directory = destination
        .parent()
        .expect("cache entries live in a directory");
    fs::create_dir_all(directory)?;
    let temporary_path = unique_temporary_path(directory);
    let written = fs::write(&temporary_path, contents)
        .and_then(|()| fs::rename(&temporary_path, destination));
    if written.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    written
}

fn unique_temporary_path(directory: &Path) -> PathBuf {
    static CREATED_COUNT: AtomicU64 = AtomicU64::new(0);
    let sequence_number = CREATED_COUNT.fetch_add(1, Ordering::Relaxed);
    directory.join(format!(".{}-{sequence_number}.tmp", std::process::id()))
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
    fn changes_the_key_when_path_size_or_modification_time_changes() {
        let modified = UNIX_EPOCH + Duration::from_secs(1000);
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, modified);
        assert_eq!(key, CacheKey::new(Path::new("/a/x.NEF"), 10, modified));
        assert_ne!(key, CacheKey::new(Path::new("/a/y.NEF"), 10, modified));
        assert_ne!(key, CacheKey::new(Path::new("/a/x.NEF"), 11, modified));
        let later = modified + Duration::from_nanos(100);
        assert_ne!(key, CacheKey::new(Path::new("/a/x.NEF"), 10, later));
    }

    #[test]
    fn stores_each_level_separately_at_its_own_size() {
        let temporary_directory = tempfile::tempdir().unwrap();
        let cache = PreviewCache::new(temporary_directory.path());
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, UNIX_EPOCH);
        assert!(cache.get(&key, CacheLevel::Thumbnail).is_none());

        cache
            .put(&key, CacheLevel::Thumbnail, &solid(640, 424))
            .unwrap();
        assert!(cache.contains(&key, CacheLevel::Thumbnail));
        assert!(!cache.contains(&key, CacheLevel::Screen));
        let jpeg = cache.get(&key, CacheLevel::Thumbnail).unwrap();
        let stored_image = decode_jpeg(&jpeg, None).unwrap();
        assert_eq!((stored_image.width, stored_image.height), (320, 212));
    }

    #[test]
    fn leaves_one_complete_entry_after_concurrent_writes() {
        let temporary_directory = tempfile::tempdir().unwrap();
        let cache = PreviewCache::new(temporary_directory.path());
        let key = CacheKey::new(Path::new("/a/x.NEF"), 10, UNIX_EPOCH);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    cache
                        .put(&key, CacheLevel::Thumbnail, &solid(320, 212))
                        .unwrap()
                });
            }
        });
        let entry_path = cache.entry_path(&key, CacheLevel::Thumbnail);
        let entry_directory = entry_path.parent().unwrap();
        assert_eq!(fs::read_dir(entry_directory).unwrap().count(), 1);
        assert!(decode_jpeg(&fs::read(entry_path).unwrap(), None).is_ok());
    }
}
