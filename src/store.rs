use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;

use crate::{
    db::Database,
    models::{CapturedClip, ClipItem, ClipRow},
};

pub const SETTING_AUTO_UPDATE: &str = "auto_update_check";
pub const SETTING_PASTE_AFTER_SELECT: &str = "paste_after_select";
pub const SETTING_CAPTURE_PAUSED: &str = "capture_paused";
pub const SETTING_THEME: &str = "theme";
pub const SETTING_HISTORY_LIMIT: &str = "history_limit";

#[derive(Clone)]
pub struct SharedStore {
    db: Arc<Mutex<Database>>,
    data_dir: Arc<PathBuf>,
    capture_paused: Arc<AtomicBool>,
    ignore_next_clipboard: Arc<AtomicBool>,
}

impl SharedStore {
    pub fn new(db: Database, data_dir: PathBuf) -> Self {
        let paused = db.setting(SETTING_CAPTURE_PAUSED).ok().flatten().as_deref() == Some("1");
        Self {
            db: Arc::new(Mutex::new(db)),
            data_dir: Arc::new(data_dir),
            capture_paused: Arc::new(AtomicBool::new(paused)),
            ignore_next_clipboard: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn data_dir(&self) -> &Path {
        self.data_dir.as_ref()
    }

    pub fn capture(&self, clip: &CapturedClip) -> Result<i64> {
        let limit = self
            .setting_i64(SETTING_HISTORY_LIMIT, 5000)
            .clamp(100, 100_000);
        let id = self
            .lock()?
            .capture_with_limit(clip, limit)
            .context("保存剪贴板记录失败")?;
        if let Some(png) = clip.image_png.as_deref() {
            let _ = write_thumbnail(self.data_dir(), id, png);
        }
        Ok(id)
    }

    pub fn list(&self, query: &str, filter: i64) -> Result<Vec<ClipRow>> {
        self.lock()?.list(query, filter, 5000)
    }

    pub fn get(&self, id: i64) -> Result<Option<ClipItem>> {
        self.lock()?.get(id)
    }

    pub fn touch(&self, id: i64) -> Result<()> {
        self.lock()?.touch(id)
    }

    pub fn toggle_favorite(&self, id: i64) -> Result<bool> {
        let db = self.lock()?;
        let item = db.get(id)?.ok_or_else(|| anyhow!("记录不存在或已被清理"))?;
        let value = !item.favorite;
        db.set_favorite(id, value)?;
        Ok(value)
    }

    pub fn toggle_pinned(&self, id: i64) -> Result<bool> {
        let db = self.lock()?;
        let item = db.get(id)?.ok_or_else(|| anyhow!("记录不存在或已被清理"))?;
        let value = !item.pinned;
        db.set_pinned(id, value)?;
        Ok(value)
    }

    pub fn delete(&self, id: i64) -> Result<()> {
        self.lock()?.delete(id)?;
        let _ = fs::remove_file(self.thumbnail_path(id));
        Ok(())
    }

    pub fn clear_unprotected(&self) -> Result<usize> {
        self.lock()?.clear_unprotected()
    }

    pub fn count(&self) -> i64 {
        self.lock().ok().and_then(|db| db.count().ok()).unwrap_or(0)
    }

    pub fn thumbnail_path(&self, id: i64) -> PathBuf {
        self.data_dir().join("thumbnails").join(format!("{id}.png"))
    }

    pub fn ensure_thumbnail(&self, id: i64) -> PathBuf {
        let path = self.thumbnail_path(id);
        if !path.exists() {
            if let Ok(Some(item)) = self.get(id) {
                if let Some(png) = item.image_png.as_deref() {
                    let _ = write_thumbnail(self.data_dir(), id, png);
                }
            }
        }
        path
    }

    pub fn ignore_next_clipboard(&self) {
        self.ignore_next_clipboard.store(true, Ordering::SeqCst);
    }

    pub fn take_ignore_next_clipboard(&self) -> bool {
        self.ignore_next_clipboard.swap(false, Ordering::SeqCst)
    }

    pub fn capture_paused(&self) -> bool {
        self.capture_paused.load(Ordering::SeqCst)
    }

    pub fn set_capture_paused(&self, paused: bool) -> Result<()> {
        self.capture_paused.store(paused, Ordering::SeqCst);
        self.set_setting(SETTING_CAPTURE_PAUSED, if paused { "1" } else { "0" })
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.lock().ok()?.setting(key).ok().flatten()
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.lock()?.set_setting(key, value)
    }

    pub fn setting_bool(&self, key: &str, default: bool) -> bool {
        self.setting(key)
            .map(|value| matches!(value.as_str(), "1" | "true" | "on"))
            .unwrap_or(default)
    }

    pub fn set_bool(&self, key: &str, value: bool) -> Result<()> {
        self.set_setting(key, if value { "1" } else { "0" })
    }

    pub fn setting_i64(&self, key: &str, default: i64) -> i64 {
        self.setting(key)
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Database>> {
        self.db
            .lock()
            .map_err(|_| anyhow!("本地历史数据库锁已损坏"))
    }
}

fn write_thumbnail(data_dir: &Path, id: i64, png: &[u8]) -> Result<()> {
    let image = image::load_from_memory(png).context("解码缩略图源图片")?;
    let rgba = image.to_rgba8();
    let ratio = (176.0 / rgba.width() as f32).min(96.0 / rgba.height() as f32);
    let width = ((rgba.width() as f32 * ratio).round() as u32).max(1);
    let height = ((rgba.height() as f32 * ratio).round() as u32).max(1);
    let thumbnail = image::imageops::resize(&rgba, width, height, FilterType::Triangle);
    let dir = data_dir.join("thumbnails");
    fs::create_dir_all(&dir)?;
    thumbnail.save(dir.join(format!("{id}.png")))?;
    Ok(())
}
