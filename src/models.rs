use serde::{Deserialize, Serialize};

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ClipItem {
    pub id: i64,
    pub kind: String,
    pub content: Option<String>,
    pub image_png: Option<Vec<u8>>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub files: Vec<String>,
    pub preview: String,
    pub hash: String,
    pub favorite: bool,
    pub pinned: bool,
    pub created_at: i64,
    pub used_at: i64,
    pub use_count: i64,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ClipRow {
    pub id: i64,
    pub kind: String,
    pub preview: String,
    pub favorite: bool,
    pub pinned: bool,
    pub created_at: i64,
    pub used_at: i64,
    pub use_count: i64,
}

#[derive(Clone, Debug)]
pub struct CapturedClip {
    pub kind: String,
    pub content: Option<String>,
    pub image_png: Option<Vec<u8>>,
    pub html: Option<Vec<u8>>,
    pub rtf: Option<Vec<u8>>,
    pub files: Vec<String>,
    pub preview: String,
    pub hash: String,
}

impl CapturedClip {
    pub fn text(text: String, html: Option<Vec<u8>>, rtf: Option<Vec<u8>>) -> Self {
        let hash = hash_parts(&["text", &text]);
        let preview = preview_text(&text, 140);
        let kind = if is_link(&text) { "link" } else { "text" };
        Self {
            kind: kind.into(),
            content: Some(text),
            image_png: None,
            html,
            rtf,
            files: Vec::new(),
            preview,
            hash,
        }
    }

    pub fn image(png: Vec<u8>, preview: String) -> Self {
        use sha2::{Digest, Sha256};
        let hash = format!("image:{:x}", Sha256::digest(&png));
        Self {
            kind: "image".into(),
            content: None,
            image_png: Some(png),
            html: None,
            rtf: None,
            files: Vec::new(),
            preview,
            hash,
        }
    }

    pub fn files(files: Vec<String>) -> Self {
        let preview = files
            .iter()
            .map(|p| {
                std::path::Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.clone())
            })
            .collect::<Vec<_>>()
            .join("  ·  ");
        let joined = files.join("\n");
        let hash = hash_parts(&["files", &joined]);
        Self {
            kind: "files".into(),
            content: None,
            image_png: None,
            html: None,
            rtf: None,
            files,
            preview: preview_text(&preview, 140),
            hash,
        }
    }
}

fn is_link(text: &str) -> bool {
    let value = text.trim();
    (value.starts_with("https://") || value.starts_with("http://"))
        && !value.chars().any(char::is_whitespace)
}

pub fn preview_text(value: &str, limit: usize) -> String {
    let compact = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        return "（空白内容）".into();
    }
    let mut chars = compact.chars();
    let mut out: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

fn hash_parts(parts: &[&str]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    format!("{:x}", hasher.finalize())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateAsset {
    pub name: String,
    pub browser_download_url: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpdateRelease {
    pub tag_name: String,
    pub html_url: String,
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<UpdateAsset>,
}

#[cfg(test)]
mod tests {
    use super::{preview_text, CapturedClip};

    #[test]
    fn preview_compacts_whitespace_and_ellipsis() {
        assert_eq!(preview_text(" hello \n  world ", 20), "hello world");
        assert_eq!(preview_text("abcdefghijklmnopqrstuvwxyz", 5), "abcd…");
    }

    #[test]
    fn standalone_http_urls_are_classified_as_links() {
        let link = CapturedClip::text(
            " https://github.com/Msg-Lbo/FuckThePaste ".into(),
            None,
            None,
        );
        assert_eq!(link.kind, "link");
        let sentence = CapturedClip::text("visit https://github.com today".into(), None, None);
        assert_eq!(sentence.kind, "text");
    }
}
