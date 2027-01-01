use std::{io, path::Path as FsPath};

#[cfg(unix)]
fn c_path(path: &FsPath) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;

    std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL byte"))
}

/// Available disk space in bytes for an unprivileged caller on the volume
/// containing `path`.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn available_space(path: &FsPath) -> io::Result<u64> {
    fn widen<T>(value: T) -> u64
    where
        u64: TryFrom<T>,
    {
        u64::try_from(value).unwrap_or(0)
    }

    let c_path = c_path(path)?;
    let mut stats: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is NUL-terminated and `stats` is a valid writable `statvfs` struct.
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stats) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let frsize = widen(stats.f_frsize);
    let unit = if frsize > 0 {
        frsize
    } else {
        widen(stats.f_bsize)
    };
    Ok(widen(stats.f_bavail).saturating_mul(unit))
}

/// `statvfs` counts blocks in 32 bits on a Mac, too few for a disk with more
/// than 16 TiB free.
#[cfg(target_os = "macos")]
pub fn available_space(path: &FsPath) -> io::Result<u64> {
    let c_path = c_path(path)?;
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is NUL-terminated and `stats` is a valid writable `statfs` struct.
    if unsafe { libc::statfs(c_path.as_ptr(), &mut stats) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(stats.f_bavail.saturating_mul(u64::from(stats.f_bsize)))
}

#[cfg(windows)]
pub fn available_space(path: &FsPath) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::ERROR_DIRECTORY;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    fn query(target: &FsPath) -> io::Result<u64> {
        let wide: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_bytes: u64 = 0;
        // SAFETY: `wide` is NUL-terminated UTF-16 and `free_bytes` is a valid out pointer.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_bytes,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(free_bytes)
        }
    }

    match query(path) {
        Err(error) if error.raw_os_error() == Some(ERROR_DIRECTORY as i32) => {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                query(parent)
            } else {
                Err(error)
            }
        }
        other => other,
    }
}

#[cfg(unix)]
#[derive(PartialEq, Eq)]
pub struct FileIdentity {
    dev: u64,
    ino: u64,
}

#[cfg(windows)]
#[derive(PartialEq, Eq)]
pub struct FileIdentity {
    volume: u32,
    index_high: u32,
    index_low: u32,
}

/// An open handle pinning a filesystem object's identity so the OS cannot
/// recycle its inode / file index while comparisons are in flight.
pub struct FileHandle {
    _file: std::fs::File,
    identity: FileIdentity,
}

impl FileHandle {
    pub fn from_path(path: &FsPath) -> io::Result<Self> {
        #[cfg(unix)]
        let file = std::fs::File::open(path)?;
        #[cfg(windows)]
        let file = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
            std::fs::OpenOptions::new()
                .access_mode(0)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)?
        };
        Self::from_file(file)
    }

    pub fn from_file(file: std::fs::File) -> io::Result<Self> {
        let identity = FileIdentity::from_file(&file)?;
        Ok(Self {
            _file: file,
            identity,
        })
    }
}

impl FileIdentity {
    pub fn from_file(file: &std::fs::File) -> io::Result<Self> {
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            let metadata = file.metadata()?;
            FileIdentity {
                dev: metadata.dev(),
                ino: metadata.ino(),
            }
        };
        #[cfg(windows)]
        let identity = {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{
                BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
            };
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: `file` is a valid open handle and `info` is a valid writable struct.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
                return Err(io::Error::last_os_error());
            }
            FileIdentity {
                volume: info.dwVolumeSerialNumber,
                index_high: info.nFileIndexHigh,
                index_low: info.nFileIndexLow,
            }
        };
        Ok(identity)
    }
}

impl PartialEq for FileHandle {
    fn eq(&self, other: &Self) -> bool {
        self.identity == other.identity
    }
}

impl Eq for FileHandle {}

pub fn is_same_file(a: &FsPath, b: &FsPath) -> io::Result<bool> {
    Ok(FileHandle::from_path(a)? == FileHandle::from_path(b)?)
}
