//! Reading and writing workspace files.

use super::*;

/// Returns false if another writer has changed the file since it was opened or saved.
pub(crate) fn write_local_file(path: &Path, before: &[u8], after: &[u8]) -> std::io::Result<bool> {
    let mut current = Vec::with_capacity(before.len());
    std::fs::File::open(path)?.take(before.len() as u64 + 1).read_to_end(&mut current)?;
    if current != before {
        return Ok(false);
    }
    std::fs::write(path, after)?;
    Ok(true)
}

pub(super) fn save_local_file(path: &Path, before: &[u8], after: &[u8]) -> std::io::Result<bool> {
    #[cfg(all(unix, not(test)))]
    {
        use crate::host::workspace::{Request, call};
        let mut body = before.to_vec();
        body.extend_from_slice(after);
        return call(Request::Write { path: path.to_owned(), before: before.len(), after: after.len() },
            &body, Duration::from_secs(5)).map(|reply| reply == [1]);
    }
    #[cfg(any(not(unix), test))]
    write_local_file(path, before, after)
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Directory {
    pub(crate) path: PathBuf,
}

impl Directory {
    pub(super) fn from_view(view: &Kkode) -> Self {
        Self { path: view.workspace.clone() }
    }

    pub(super) fn safe_file(rel: &str) -> Result<String, String> {
        if rel.is_empty() || rel.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err("Expected a file inside the workspace.".into());
        }
        Ok(crate::platform::quote_posix(&format!("./{rel}")))
    }

    pub(super) fn read_file_preview(&self, rel: &str) -> Result<Vec<u8>, String> {
        let limit = if matches!(media_kind_for(rel), Some(MediaKind::Image(_))) {
            MEDIA_PREVIEW_MAX_BYTES
        } else {
            EDIT_MAX_BYTES
        };
        self.read_local(rel, Some(limit + 1))
    }

    fn read_local(&self, rel: &str, limit: Option<usize>) -> Result<Vec<u8>, String> {
        let path = self.path.join(rel);
        #[cfg(all(unix, not(test)))]
        return crate::host::workspace::call(crate::host::workspace::Request::Read { path, limit },
            &[], Duration::from_secs(15)).map_err(|error| error.to_string());
        #[cfg(any(not(unix), test))]
        {
            let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
            let mut bytes = Vec::new();
            file.take(limit.map_or(u64::MAX, |limit| limit as u64)).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
            Ok(bytes)
        }
    }

    /// Every file and folder (folders end in `/`), for quick open.
    pub(super) fn files(&self) -> Result<Vec<String>, String> {
        #[cfg(all(unix, not(test)))]
        {
            let bytes = crate::host::workspace::call(crate::host::workspace::Request::Entries {root: self.path.clone()},
                &[], Duration::from_secs(30)).map_err(|error| error.to_string())?;
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())
        }
        #[cfg(any(not(unix), test))]
        Ok(compose::list_project_entries(&self.path, true))
    }

    pub(super) fn change_file(&self, change: &FileChange) -> Result<(), String> {
        #[cfg(all(unix, not(test)))]
        return crate::host::workspace::call(crate::host::workspace::Request::Change {root: self.path.clone(), change: change.clone()},
            &[], Duration::from_secs(10)).map(|_| ()).map_err(|error| error.to_string());
        #[cfg(any(not(unix), test))]
        self.change_local(change)
    }

    pub(crate) fn change_local(&self, change: &FileChange) -> Result<(), String> {
        let local = |relative| self.local_entry(relative);
        match change {
            FileChange::Create { path, directory: true } => std::fs::create_dir(local(path)?),
            FileChange::Create { path, directory: false } => {
                std::fs::OpenOptions::new().write(true).create_new(true).open(local(path)?).map(|_| ())
            }
            FileChange::Rename { from, to } => rename_without_replace(&local(from)?, &local(to)?),
            FileChange::Delete(path) => return trash(&local(path)?),
        }.map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => "An item with that name already exists.".into(),
            _ => e.to_string(),
        })
    }

    pub(super) fn local_entry(&self, relative: &str) -> Result<PathBuf, String> {
        entry_path(relative)?;
        let root = self.path.canonicalize().map_err(|e| e.to_string())?;
        let parent = root.join(parent_path(relative)).canonicalize().map_err(|e| e.to_string())?;
        if !parent.starts_with(&root) {
            return Err("Expected a folder inside the workspace.".into());
        }
        Ok(parent.join(file_name(relative)))
    }
}

pub(super) fn entry_path(relative: &str) -> Result<String, String> {
    if relative.split('/').any(|part| part.eq_ignore_ascii_case(".git") || part.contains('\0')
        || (cfg!(windows) && part.contains(['\\', ':'])))
        || !Path::new(relative).components().all(|p| matches!(p, std::path::Component::Normal(_)))
    {
        return Err("Expected a path inside the workspace.".into());
    }
    Directory::safe_file(relative)
}

/// Copy an external item without following symlinks or replacing existing items.
pub(super) fn import_local(dir: &Directory, source: &Path, folder: &str) -> Result<(), String> {
    let name = source.file_name().and_then(|n| n.to_str()).ok_or("Invalid file name.")?;
    let relative = named_child(folder, name)?;
    let destination = dir.local_entry(&relative)?;
    fn copy(source: &Path, destination: &Path) -> std::io::Result<()> {
        let metadata = std::fs::symlink_metadata(source)?;
        if metadata.is_symlink() { return Err(std::io::Error::other("Symlinks cannot be imported.")); }
        if metadata.is_dir() {
            std::fs::create_dir(destination)?;
            let result = (|| {
                for entry in std::fs::read_dir(source)? {
                    let entry = entry?;
                    copy(&entry.path(), &destination.join(entry.file_name()))?;
                }
                Ok(())
            })();
            if result.is_err() { let _ = std::fs::remove_dir_all(destination); }
            result
        } else if metadata.is_file() {
            let mut input = std::fs::File::open(source)?;
            let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(destination)?;
            let result = std::io::copy(&mut input, &mut output).map(|_| ());
            if result.is_err() { let _ = std::fs::remove_file(destination); }
            result
        } else { Err(std::io::Error::other("Only files and folders can be imported.")) }
    }
    let canonical_source = source.canonicalize().map_err(|e| e.to_string())?;
    if destination.parent().is_some_and(|p| p.starts_with(&canonical_source)) {
        return Err("Cannot copy a folder into itself.".into());
    }
    copy(source, &destination).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists {
        format!("An item named “{name}” already exists.")
    } else { e.to_string() })
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) fn rename_without_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    // On a case-insensitive volume the two names can refer to the same file.
    let from_name = from.file_name().and_then(|name| name.to_str());
    let to_name = to.file_name().and_then(|name| name.to_str());
    if let (Some(a), Some(b)) = (from_name, to_name)
        && a != b && a.eq_ignore_ascii_case(b)
        && let (Ok(source), Ok(target)) = (from.symlink_metadata(), to.symlink_metadata())
    {
        use std::os::unix::fs::MetadataExt;
        if source.dev() == target.dev() && source.ino() == target.ino() {
            // A second spelling that exists as its own directory entry is a hard link.
            if !std::fs::read_dir(to.parent().unwrap())?.flatten().any(|entry| entry.file_name() == b) {
                return std::fs::rename(from, to);
            }
        }
    }
    renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
pub(super) fn rename_without_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |path: &Path| path.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    // MoveFileW fails if another item already occupies the destination.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub(super) fn rename_without_replace(from: &Path, to: &Path) -> std::io::Result<()> {
    match to.symlink_metadata() {
        Ok(_) => Err(std::io::ErrorKind::AlreadyExists.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::rename(from, to),
        Err(e) => Err(e),
    }
}
