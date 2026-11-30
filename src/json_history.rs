// Each immutable file holds one original input. Only previews are read when the page opens.
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LIMIT: usize = 10;
const MAX_BYTES: u64 = (super::ui::EDIT_LIMIT * 4) as u64;

#[derive(Clone)]
pub struct Entry {
    path: PathBuf,
    order: u128,
    hash: u64,
    pub label: String,
}

impl Entry {
    pub fn load(&self) -> io::Result<String> {
        let mut input = String::new();
        File::open(&self.path)?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut input)?;
        if input.len() as u64 > MAX_BYTES || input.contains('\0') {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "无效的历史记录"));
        }
        Ok(input)
    }
}

pub fn directory() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("QingXia")
            .join("json-history"),
    )
}

pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    let files = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let mut entries = Vec::new();
    for item in files {
        let item = item?;
        let name = item.file_name();
        let Some((order, hash)) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".json"))
            .and_then(|s| s.split_once('-'))
            .and_then(|(order, hash)| {
                Some((
                    order.parse::<u128>().ok()?,
                    u64::from_str_radix(hash, 16).ok()?,
                ))
            })
        else {
            continue;
        };
        if item.file_type()?.is_file() {
            entries.push(Entry {
                path: item.path(),
                order,
                hash,
                label: String::new(),
            });
        }
    }
    entries.sort_unstable_by_key(|e| std::cmp::Reverse(e.order));
    for entry in entries.iter_mut().take(LIMIT) {
        let mut bytes = Vec::new();
        File::open(&entry.path)?.take(256).read_to_end(&mut bytes)?;
        entry.label = String::from_utf8_lossy(&bytes)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(32)
            .collect();
        if entry.label.is_empty() {
            entry.label = "JSON 文本".into();
        }
    }
    Ok(entries)
}

pub fn remember(dir: &Path, input: &str) -> io::Result<Vec<Entry>> {
    fs::create_dir_all(dir)?;
    // Multiple running versions must never overwrite each other's staging file.
    let _guard = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join("history.lock"))?;
    let mut entries = list(dir)?;
    let mut hasher = DefaultHasher::new();
    input.hash(&mut hasher);
    let hash = hasher.finish();
    let duplicate = entries.iter().position(|e| {
        e.hash == hash
            && fs::metadata(&e.path).is_ok_and(|m| m.len() == input.len() as u64)
            && e.load().is_ok_and(|s| s == input)
    });
    if duplicate != Some(0) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let order = entries
            .first()
            .map_or(now, |e| now.max(e.order.saturating_add(1)));
        let path = dir.join(format!("{order}-{hash:016x}.json"));
        if let Some(i) = duplicate {
            fs::rename(&entries[i].path, &path)?;
            entries.remove(i);
        } else {
            let staged = dir.join("pending.tmp");
            let mut file = File::create(&staged)?;
            file.write_all(input.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(staged, &path)?;
        }
        entries.insert(
            0,
            Entry {
                path,
                order,
                hash,
                label: String::new(),
            },
        );
    }
    for old in entries.iter().skip(LIMIT) {
        fs::remove_file(&old.path)?;
    }
    list(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_persists_and_deduplicates_inputs() {
        let dir = std::env::temp_dir().join(format!("qingxia-history-{}", uuid::Uuid::new_v4()));
        assert!(list(&dir).unwrap().is_empty());
        for n in 0..12 {
            remember(&dir, &format!(r#"{{"n":{n}}}"#)).unwrap();
        }
        let latest = remember(&dir, r#"{"n":5}"#).unwrap();
        assert_eq!(latest.len(), LIMIT);
        assert_eq!(latest[0].load().unwrap(), r#"{"n":5}"#);
        assert_eq!(list(&dir).unwrap()[1].load().unwrap(), r#"{"n":11}"#);
        assert_eq!(latest.last().unwrap().load().unwrap(), r#"{"n":2}"#);
        assert_eq!(
            remember(&dir, r#"{"n":5}"#).unwrap()[0].order,
            latest[0].order
        );
        for e in latest {
            fs::remove_file(e.path).unwrap();
        }
        fs::remove_file(dir.join("history.lock")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
