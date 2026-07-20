//! Application state and the actions the UI can trigger.

use std::io;
use std::path::{Path, PathBuf};

use crate::fs::{self, Entry};

/// What a pending clipboard operation will do on paste.
#[derive(Clone, Copy, PartialEq)]
pub enum ClipMode {
    Copy,
    Cut,
}

/// The interactive prompt currently shown in the status bar, if any.
pub enum Prompt {
    /// Create a new file with the typed name.
    NewFile,
    /// Create a new directory with the typed name.
    NewDir,
    /// Rename the selected entry to the typed name.
    Rename,
    /// Confirm deletion of the selected entry (expects `y`).
    Delete,
    /// Filter the current listing by the typed substring.
    Filter,
}

pub struct App {
    /// Directory currently displayed in the main column.
    pub cwd: PathBuf,
    /// Entries of `cwd` after filtering.
    pub entries: Vec<Entry>,
    /// Index of the highlighted entry within `entries`.
    pub selected: usize,
    /// Whether dotfiles are shown.
    pub show_hidden: bool,
    /// Active filter substring (case-insensitive); empty means no filter.
    pub filter: String,

    /// Pending clipboard: the source path and whether it is copy or cut.
    pub clipboard: Option<(PathBuf, ClipMode)>,

    /// Active prompt and its input buffer.
    pub prompt: Option<Prompt>,
    pub input: String,

    /// Transient message shown in the status bar.
    pub message: String,

    /// Set to true to exit the main loop.
    pub should_quit: bool,
}

impl App {
    pub fn new(start: PathBuf) -> io::Result<Self> {
        let mut app = App {
            cwd: start,
            entries: Vec::new(),
            selected: 0,
            show_hidden: false,
            filter: String::new(),
            clipboard: None,
            prompt: None,
            input: String::new(),
            message: String::new(),
            should_quit: false,
        };
        app.reload();
        Ok(app)
    }

    /// The currently highlighted entry, if the listing is non-empty.
    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    /// Re-read `cwd`, applying the hidden-file toggle and filter, and clamp
    /// the selection so it stays in range.
    pub fn reload(&mut self) {
        match fs::read_dir(&self.cwd, self.show_hidden) {
            Ok(mut entries) => {
                if !self.filter.is_empty() {
                    let needle = self.filter.to_ascii_lowercase();
                    entries.retain(|e| e.name.to_ascii_lowercase().contains(&needle));
                }
                self.entries = entries;
            }
            Err(e) => {
                self.message = format!("read error: {e}");
                self.entries = Vec::new();
            }
        }
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
    }

    // --- navigation ---------------------------------------------------------

    pub fn move_down(&mut self) {
        if !self.entries.is_empty() && self.selected + 1 < self.entries.len() {
            self.selected += 1;
        }
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_top(&mut self) {
        self.selected = 0;
    }

    pub fn move_bottom(&mut self) {
        self.selected = self.entries.len().saturating_sub(1);
    }

    pub fn page(&mut self, delta: isize) {
        let len = self.entries.len();
        if len == 0 {
            return;
        }
        let cur = self.selected as isize;
        let next = (cur + delta).clamp(0, len as isize - 1);
        self.selected = next as usize;
    }

    /// Enter the highlighted directory, or leave a file to be opened by caller.
    pub fn enter(&mut self) -> Option<PathBuf> {
        let entry = self.current()?;
        let (target, is_dir) = (entry.path.clone(), entry.is_dir);
        if is_dir {
            self.cwd = target;
            self.selected = 0;
            self.filter.clear();
            self.reload();
            None
        } else {
            Some(target)
        }
    }

    /// Go to the parent directory, keeping the child highlighted.
    pub fn go_parent(&mut self) {
        if let Some(parent) = self.cwd.parent().map(Path::to_path_buf) {
            let prev = self
                .cwd
                .file_name()
                .map(|n| n.to_string_lossy().into_owned());
            self.cwd = parent;
            self.filter.clear();
            self.reload();
            if let Some(name) = prev {
                if let Some(idx) = self.entries.iter().position(|e| e.name == name) {
                    self.selected = idx;
                }
            }
        }
    }

    pub fn go_home(&mut self) {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            self.cwd = home;
            self.selected = 0;
            self.filter.clear();
            self.reload();
        }
    }

    pub fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.reload();
    }

    // --- clipboard / file operations ---------------------------------------

    pub fn yank(&mut self, mode: ClipMode) {
        if let Some(e) = self.current() {
            let path = e.path.clone();
            let name = e.name.clone();
            self.clipboard = Some((path, mode));
            self.message = match mode {
                ClipMode::Copy => format!("yanked {name}"),
                ClipMode::Cut => format!("cut {name}"),
            };
        }
    }

    pub fn paste(&mut self) {
        let Some((src, mode)) = self.clipboard.clone() else {
            self.message = "clipboard empty".into();
            return;
        };
        let Some(file_name) = src.file_name() else {
            self.message = "invalid source".into();
            return;
        };
        let dest = unique_dest(&self.cwd.join(file_name));

        let result = match mode {
            ClipMode::Copy => copy_recursive(&src, &dest),
            ClipMode::Cut => std::fs::rename(&src, &dest).or_else(|_| {
                // rename fails across filesystems; fall back to copy + delete.
                copy_recursive(&src, &dest).and_then(|_| remove_path(&src))
            }),
        };

        match result {
            Ok(()) => {
                self.message = format!("pasted into {}", dest.display());
                if mode == ClipMode::Cut {
                    self.clipboard = None;
                }
                self.reload();
            }
            Err(e) => self.message = format!("paste failed: {e}"),
        }
    }

    pub fn delete_selected(&mut self) {
        let Some(target) = self.current().map(|e| e.path.clone()) else {
            return;
        };
        match remove_path(&target) {
            Ok(()) => {
                self.message = format!("deleted {}", target.display());
                self.reload();
            }
            Err(e) => self.message = format!("delete failed: {e}"),
        }
    }

    pub fn create_file(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        match std::fs::File::create(self.cwd.join(name)) {
            Ok(_) => {
                self.message = format!("created {name}");
                self.reload();
                self.select_by_name(name);
            }
            Err(e) => self.message = format!("create failed: {e}"),
        }
    }

    pub fn create_dir(&mut self, name: &str) {
        if name.is_empty() {
            return;
        }
        match std::fs::create_dir(self.cwd.join(name)) {
            Ok(()) => {
                self.message = format!("created {name}/");
                self.reload();
                self.select_by_name(name);
            }
            Err(e) => self.message = format!("mkdir failed: {e}"),
        }
    }

    pub fn rename_selected(&mut self, new_name: &str) {
        if new_name.is_empty() {
            return;
        }
        let Some(src) = self.current().map(|e| e.path.clone()) else {
            return;
        };
        let dest = self.cwd.join(new_name);
        match std::fs::rename(&src, &dest) {
            Ok(()) => {
                self.message = format!("renamed to {new_name}");
                self.reload();
                self.select_by_name(new_name);
            }
            Err(e) => self.message = format!("rename failed: {e}"),
        }
    }

    fn select_by_name(&mut self, name: &str) {
        if let Some(idx) = self.entries.iter().position(|e| e.name == name) {
            self.selected = idx;
        }
    }
}

/// Find a non-colliding destination path by appending `_copy`, `_copy2`, ...
fn unique_dest(dest: &Path) -> PathBuf {
    if !dest.exists() {
        return dest.to_path_buf();
    }
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let stem = dest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = dest.extension().map(|s| s.to_string_lossy().into_owned());

    for n in 1.. {
        let suffix = if n == 1 { "_copy".to_string() } else { format!("_copy{n}") };
        let name = match &ext {
            Some(ext) => format!("{stem}{suffix}.{ext}"),
            None => format!("{stem}{suffix}"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

/// Recursively copy a file or directory tree.
fn copy_recursive(src: &Path, dest: &Path) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    if meta.is_dir() {
        std::fs::create_dir_all(dest)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &dest.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(src, dest).map(|_| ())
    }
}

/// Remove a file or a directory tree.
fn remove_path(path: &Path) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Create a unique scratch directory under the system temp dir.
    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tuimgr_test_{tag}_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unique_dest_appends_copy_suffix() {
        let dir = scratch("unique");
        let file = dir.join("a.txt");
        fs::write(&file, b"x").unwrap();

        // First collision -> `_copy`, second -> `_copy2`.
        let d1 = unique_dest(&file);
        assert_eq!(d1.file_name().unwrap(), "a_copy.txt");

        fs::write(&d1, b"x").unwrap();
        let d2 = unique_dest(&file);
        assert_eq!(d2.file_name().unwrap(), "a_copy2.txt");

        // A free path is returned unchanged.
        let free = dir.join("free.txt");
        assert_eq!(unique_dest(&free), free);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn copy_recursive_copies_tree() {
        let dir = scratch("copytree");
        let src = dir.join("src");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("top.txt"), b"top").unwrap();
        fs::write(src.join("nested/inner.txt"), b"inner").unwrap();

        let dest = dir.join("dest");
        copy_recursive(&src, &dest).unwrap();

        assert_eq!(fs::read(dest.join("top.txt")).unwrap(), b"top");
        assert_eq!(fs::read(dest.join("nested/inner.txt")).unwrap(), b"inner");

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn navigation_reload_and_filter() {
        let dir = scratch("nav");
        fs::create_dir(dir.join("zdir")).unwrap();
        fs::write(dir.join("alpha.txt"), b"a").unwrap();
        fs::write(dir.join("beta.txt"), b"b").unwrap();

        let mut app = App::new(dir.clone()).unwrap();
        // Directories sort before files.
        assert_eq!(app.entries[0].name, "zdir");
        assert!(app.entries[0].is_dir);
        assert_eq!(app.entries.len(), 3);

        // Filter narrows to matching names.
        app.filter = "alpha".into();
        app.reload();
        assert_eq!(app.entries.len(), 1);
        assert_eq!(app.entries[0].name, "alpha.txt");

        // Selection is clamped when the listing shrinks.
        app.selected = 5;
        app.reload();
        assert!(app.selected < app.entries.len());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn create_and_delete_roundtrip() {
        let dir = scratch("crud");
        let mut app = App::new(dir.clone()).unwrap();

        app.create_dir("things");
        assert!(dir.join("things").is_dir());

        app.create_file("note.md");
        assert!(dir.join("note.md").is_file());
        // The newly created file becomes the selection.
        assert_eq!(app.current().unwrap().name, "note.md");

        app.rename_selected("renamed.md");
        assert!(dir.join("renamed.md").is_file());
        assert!(!dir.join("note.md").exists());

        app.delete_selected();
        assert!(!dir.join("renamed.md").exists());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn hidden_files_toggle() {
        let dir = scratch("hidden");
        fs::write(dir.join("visible.txt"), b"v").unwrap();
        fs::write(dir.join(".secret"), b"s").unwrap();

        let mut app = App::new(dir.clone()).unwrap();
        assert_eq!(app.entries.len(), 1);

        app.toggle_hidden();
        assert_eq!(app.entries.len(), 2);

        fs::remove_dir_all(&dir).ok();
    }
}
