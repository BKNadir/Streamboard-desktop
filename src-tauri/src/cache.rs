//! Cache des sons ajoutés par lien, comme dans le plugin Stream Deck.
//! Le lien d'origine reste dans la config : si le cache est vidé, le son est
//! retéléchargé à la prochaine lecture.

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 50 * 1024 * 1024;

pub fn path_for(dir: &Path, url: &str) -> PathBuf {
    let hash = Sha256::digest(url.as_bytes());
    let hex: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{hex}.{}", extension(url)))
}

fn extension(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, ext)) => {
            let e = ext.to_ascii_lowercase();
            if matches!(e.as_str(), "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac") {
                e
            } else {
                "mp3".into()
            }
        }
        None => "mp3".into(),
    }
}

/// Télécharge (bloquant) si absent du cache, et renvoie le chemin local.
pub fn ensure(dir: &Path, url: &str) -> anyhow::Result<PathBuf> {
    let dest = path_for(dir, url);
    if dest.exists() {
        return Ok(dest);
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        anyhow::bail!("lien invalide");
    }
    std::fs::create_dir_all(dir)?;
    let resp = reqwest::blocking::Client::builder()
        .user_agent("StreamBoard")
        .timeout(std::time::Duration::from_secs(60))
        .build()?
        .get(url)
        .send()?
        .error_for_status()?;
    if resp.content_length().is_some_and(|l| l > MAX_BYTES) {
        anyhow::bail!("fichier trop gros (50 Mo max)");
    }
    let mut buf = Vec::new();
    resp.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_BYTES {
        anyhow::bail!("fichier trop gros (50 Mo max)");
    }
    let tmp = dest.with_extension("part");
    std::fs::write(&tmp, &buf)?;
    std::fs::rename(&tmp, &dest)?;
    Ok(dest)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheInfo {
    pub dir: String,
    pub count: usize,
    pub bytes: u64,
}

pub fn info(dir: &Path) -> CacheInfo {
    let (mut count, mut bytes) = (0, 0);
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_file() {
                    count += 1;
                    bytes += m.len();
                }
            }
        }
    }
    CacheInfo {
        dir: dir.display().to_string(),
        count,
        bytes,
    }
}

pub fn clear(dir: &Path) -> anyhow::Result<()> {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            if e.path().is_file() {
                std::fs::remove_file(e.path())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_names_and_extensions() {
        let d = Path::new("/c");
        let a = path_for(d, "https://x.com/son.WAV?v=2");
        assert!(a.to_string_lossy().ends_with(".wav"));
        assert_eq!(a, path_for(d, "https://x.com/son.WAV?v=2"));
        assert!(path_for(d, "https://x.com/play?id=3")
            .to_string_lossy()
            .ends_with(".mp3"));
    }
}
