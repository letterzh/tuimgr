//! Filesystem model: reading directories and describing entries.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

/// A broad classification used to pick a color/icon for an entry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    Symlink,
    Exec,
    Image,
    Video,
    Audio,
    Archive,
    Code,
    Doc,
    File,
}

/// A single directory entry with the metadata we care about.
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub is_dir: bool,
    pub size: u64,
    #[cfg(unix)]
    pub mode: u32,
}

impl Entry {
    fn from_dir_entry(de: &fs::DirEntry) -> Self {
        let path = de.path();
        let name = de.file_name().to_string_lossy().into_owned();

        // symlink_metadata does not follow links, so we can detect them.
        let link_meta = fs::symlink_metadata(&path).ok();
        let is_symlink = link_meta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);

        // For everything else we want the target's metadata.
        let meta = fs::metadata(&path).ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);

        #[cfg(unix)]
        let mode = meta.as_ref().map(|m| m.permissions().mode()).unwrap_or(0);

        let kind = classify(
            &name,
            is_dir,
            is_symlink,
            #[cfg(unix)]
            mode,
        );

        Entry {
            name,
            path,
            kind,
            is_dir,
            size,
            #[cfg(unix)]
            mode,
        }
    }

    /// Human-readable size like `4.2K`, `1.1G`. Directories return `-`.
    pub fn size_str(&self) -> String {
        if self.is_dir {
            return "-".into();
        }
        const UNITS: [&str; 6] = ["B", "K", "M", "G", "T", "P"];
        let mut size = self.size as f64;
        let mut unit = 0;
        while size >= 1024.0 && unit < UNITS.len() - 1 {
            size /= 1024.0;
            unit += 1;
        }
        if unit == 0 {
            format!("{}{}", self.size, UNITS[unit])
        } else {
            format!("{:.1}{}", size, UNITS[unit])
        }
    }

    /// A `-rwxr-xr-x` style permission string (unix only).
    #[cfg(unix)]
    pub fn perms_str(&self) -> String {
        let m = self.mode;
        let type_ch = if self.is_dir { 'd' } else { '-' };
        let rwx = |shift: u32| -> String {
            let bits = (m >> shift) & 0b111;
            format!(
                "{}{}{}",
                if bits & 0b100 != 0 { 'r' } else { '-' },
                if bits & 0b010 != 0 { 'w' } else { '-' },
                if bits & 0b001 != 0 { 'x' } else { '-' },
            )
        };
        format!("{}{}{}{}", type_ch, rwx(6), rwx(3), rwx(0))
    }

    #[cfg(not(unix))]
    pub fn perms_str(&self) -> String {
        if self.is_dir { "<dir>".into() } else { "<file>".into() }
    }
}

#[cfg(unix)]
fn classify(name: &str, is_dir: bool, is_symlink: bool, mode: u32) -> Kind {
    if is_symlink {
        return Kind::Symlink;
    }
    if is_dir {
        return Kind::Dir;
    }
    if mode & 0o111 != 0 {
        return Kind::Exec;
    }
    classify_by_ext(name)
}

#[cfg(not(unix))]
fn classify(name: &str, is_dir: bool, is_symlink: bool) -> Kind {
    if is_symlink {
        return Kind::Symlink;
    }
    if is_dir {
        return Kind::Dir;
    }
    classify_by_ext(name)
}

fn classify_by_ext(name: &str) -> Kind {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "svg" | "webp" | "ico" | "tiff" => Kind::Image,
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "wmv" | "m4v" => Kind::Video,
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" => Kind::Audio,
        "zip" | "tar" | "gz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "tgz" => Kind::Archive,
        "rs" | "go" | "c" | "h" | "cpp" | "hpp" | "py" | "js" | "ts" | "jsx" | "tsx" | "java"
        | "rb" | "php" | "sh" | "lua" | "vim" | "toml" | "yaml" | "yml" | "json" | "html"
        | "css" | "sql" => Kind::Code,
        "md" | "txt" | "pdf" | "doc" | "docx" | "odt" | "rtf" | "tex" => Kind::Doc,
        _ => Kind::File,
    }
}

/// Read a directory into a sorted list of entries.
///
/// Sorting is: directories first, then case-insensitive by name. When
/// `show_hidden` is false, dotfiles are skipped.
pub fn read_dir(path: &Path, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(path)?
        .filter_map(|res| res.ok())
        .filter(|de| show_hidden || !de.file_name().to_string_lossy().starts_with('.'))
        .map(|de| Entry::from_dir_entry(&de))
        .collect();

    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        _ => a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()),
    });

    Ok(entries)
}
