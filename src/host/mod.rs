//! Vibe Host: a private background process that owns the desktop's agent
//! processes, terminal shells and file and version-control work, so they
//! outlive a window and keep running across a restart. The desktop starts
//! it on its first workspace operation and talks to it over same-user Unix
//! sockets under `~/.gx/host`.
pub(crate) mod acp_client;
pub(crate) mod command;
pub(crate) mod ipc;
pub(crate) mod protocol;
pub(crate) mod workspace;

use std::{
    fs::{self, DirBuilder, OpenOptions},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::PathBuf,
};

type Result<T> = std::result::Result<T, String>;

/// Set when this process is Vibe Host. Code shared with the desktop must
/// then do its work in-process rather than asking a host, or it would start
/// another host.
static IN_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn in_host() -> bool {
    IN_HOST.load(std::sync::atomic::Ordering::Acquire)
}

/// The executable a desktop-started host runs: the AppImage itself on Linux.
pub(crate) fn launch_exe() -> std::io::Result<PathBuf> {
    std::env::var_os("APPIMAGE")
        .filter(|_| cfg!(target_os = "linux"))
        .map(PathBuf::from)
        .map_or_else(std::env::current_exe, Ok)
}

/// Which build this process is running, read once when the process starts.
/// An update or a rebuild replaces the executable, so its size and
/// modification time change even when the version number does not.
pub(crate) fn build_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        let stamp = launch_exe().and_then(fs::metadata).ok().map(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |time| time.as_nanos());
            format!("{}-{modified}", meta.len())
        });
        format!("{}-{}", env!("CARGO_PKG_VERSION"), stamp.unwrap_or_default())
    })
}

pub(crate) fn host_dir() -> Result<PathBuf> {
    let dir = match std::env::var_os("VIBE_HOST_STATE_DIR") {
        Some(path) => PathBuf::from(path),
        None => crate::platform::gx_dir()
            .ok_or("No home directory.")?
            .join("host"),
    };
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| e.to_string())?;
    let metadata = fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if !metadata.is_dir()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != rustix::process::getuid().as_raw()
    {
        return Err("The Vibe host directory must be private and owned by this user.".into());
    }
    Ok(dir)
}

pub(crate) fn run(mut args: impl Iterator<Item = String>) -> Result<()> {
    if args.next().as_deref() != Some("serve") {
        return Err("Usage: gx host serve".into());
    }
    IN_HOST.store(true, std::sync::atomic::Ordering::Release);
    build_id();
    raise_file_limit();
    let dir = host_dir()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "Vibe Host is already running.")?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    crate::pty_host::listen(&dir).map_err(|error| error.to_string())?;
    ipc::listen(&dir).map_err(|error| error.to_string())?;
    loop {
        std::thread::park();
    }
}

/// The host owns pipes and sockets for many simultaneous conversations.
/// Finder-launched processes commonly inherit a soft limit of only 256.
fn raise_file_limit() {
    unsafe {
        let mut limit = std::mem::MaybeUninit::<libc::rlimit>::uninit();
        if libc::getrlimit(libc::RLIMIT_NOFILE, limit.as_mut_ptr()) != 0 { return; }
        let mut limit = limit.assume_init();
        let target = limit.rlim_max.min(4096);
        if limit.rlim_cur < target {
            limit.rlim_cur = target;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &limit) != 0 {
                eprintln!("vibe host: could not raise the open file limit: {}", std::io::Error::last_os_error());
            }
        }
    }
}
