use std::ffi::OsString;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, RawHandle};
use std::path::{Path, PathBuf};

const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

/// The `data` folder beside the running exe when there is one (a copy carried around in a folder), else
/// `%LOCALAPPDATA%\potato-radar`. Asked for afresh on every call: the window and its server are two processes of the
/// same exe and so agree.
///
/// The Store version has a name of its own there: Windows lays a package's private folder over the real one, and where
pub fn dir() -> PathBuf {
    pick(std::env::current_exe().ok().as_deref(), std::env::var_os("LOCALAPPDATA"), store())
}

/// The same for another running copy of the program, `process` at `exe`: the Store version has its own.
pub fn of(exe: &Path, process: BorrowedHandle) -> PathBuf {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetPackageFullName(process: RawHandle, len: *mut u32, name: *mut u16) -> u32;
    }
    // as in `store`, asked of the other process
    let store = unsafe { GetPackageFullName(process.as_raw_handle(), &mut 0, std::ptr::null_mut()) == ERROR_INSUFFICIENT_BUFFER };
    pick(Some(exe), std::env::var_os("LOCALAPPDATA"), store)
}

fn pick(exe: Option<&Path>, local: Option<OsString>, store: bool) -> PathBuf {
    let beside = exe.and_then(Path::parent).map(|d| d.join("data")).filter(|d| d.is_dir());
    beside.unwrap_or_else(|| PathBuf::from(local.unwrap_or_default()).join(if store { "potato-radar-store" } else { "potato-radar" }))
}

fn strip_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(windows)]
fn package_family_name() -> Option<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentPackageFamilyName(len: *mut u32, name: *mut u16) -> u32;
    }
    let mut len = 0u32;
    if unsafe { GetCurrentPackageFamilyName(&mut len, std::ptr::null_mut()) } != ERROR_INSUFFICIENT_BUFFER || len <= 1 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    if unsafe { GetCurrentPackageFamilyName(&mut len, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(not(windows))]
fn package_family_name() -> Option<String> {
    None
}

fn resolve_shell_path(
    path: &Path,
    canonical: Option<PathBuf>,
    local_appdata: Option<&Path>,
    pfn: Option<&str>,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let clean = strip_verbatim(path);
    let canon = canonical.as_deref().map(strip_verbatim);
    if let Some(c) = &canon {
        let lower = c.to_string_lossy().to_ascii_lowercase();
        if lower.contains(r"\localcache\local\") {
            return c.clone();
        }
    }
    if let (Some(local), Some(pfn)) = (local_appdata, pfn.filter(|s| !s.is_empty())) {
        let clean_str = clean.to_string_lossy();
        let local_str = local.to_string_lossy();
        let local_trim = local_str.trim_end_matches(['\\', '/']);
        if clean_str.get(..local_trim.len()).is_some_and(|p| p.eq_ignore_ascii_case(local_trim))
            && clean_str.as_bytes().get(local_trim.len()).is_some_and(|b| matches!(*b, b'\\' | b'/'))
        {
            let rel = clean_str[local_trim.len() + 1..].trim_start_matches(['\\', '/']);
            let candidate = local.join("Packages").join(pfn).join("LocalCache").join("Local").join(rel);
            if exists(&candidate) {
                return candidate;
            }
        }
    }
    canon.unwrap_or(clean)
}

/// Physical folder path safe to pass to unpackaged processes such as Explorer (`ShellExecuteW`), resolving MSIX
/// `%LOCALAPPDATA%` write-virtualized paths to `Packages\<PFN>\LocalCache\Local\...` when present.
pub fn shell_path(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).ok();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let pfn = package_family_name();
    resolve_shell_path(path, canonical, local.as_deref(), pfn.as_deref(), |p| p.exists())
}

/// for no release and puts none in, uses its own data folder, and only asks the author's server, sending up nothing.
pub const fn store() -> bool {
    cfg!(feature = "msix")
}

/// `"portable"` when `dir` is the `data` folder beside the running exe, else `"appdata"`.
pub fn kind(dir: &Path) -> &'static str {
    let portable = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("data"))).is_some_and(|p| p.is_dir() && p == dir);
    if portable { "portable" } else { "appdata" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_reports_appdata_for_temp_dir() {
        assert_eq!(kind(&std::env::temp_dir().join("no-such-portable-data")), "appdata");
    }

    #[test]
    fn a_data_folder_beside_the_exe_wins() {
        let dir = std::env::temp_dir().join(format!("potato-radar-data-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (exe, local) = (dir.join("radar-app.exe"), Some(OsString::from(r"C:\Users\x\AppData\Local")));
        let without = pick(Some(&exe), local.clone(), false);
        // a file of that name is not a data folder
        std::fs::write(dir.join("data"), "").unwrap();
        let file = pick(Some(&exe), local.clone(), false);
        std::fs::remove_file(dir.join("data")).unwrap();
        std::fs::create_dir(dir.join("data")).unwrap();
        let with = pick(Some(&exe), local.clone(), false);
        std::fs::remove_dir_all(&dir).unwrap();
        let usual = PathBuf::from(r"C:\Users\x\AppData\Local\potato-radar");
        assert_eq!((without, file, with), (usual.clone(), usual.clone(), dir.join("data")));
        assert_eq!(pick(None, local.clone(), false), usual);
        assert_eq!(pick(None, local, true), PathBuf::from(r"C:\Users\x\AppData\Local\potato-radar-store"));
    }

    #[test]
    fn store_matches_msix_feature() {
        assert_eq!(store(), cfg!(feature = "msix"));
    }

    #[test]
    fn tests_that_move_localappdata_are_followed() {
        // no test exe has a `data` folder beside it, so the environment decides, as before this function
        let leaf = if cfg!(feature = "msix") { "potato-radar-store" } else { "potato-radar" };
        assert_eq!(dir(), PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(leaf));
    }

    #[test]
    fn resolve_shell_path_remaps_msix_virtualized_localappdata_and_strips_verbatim() {
        let local = Path::new(r"C:\Users\Alice\AppData\Local");
        let logical = Path::new(r"c:\users\alice\appdata\local\potato-radar-store\friends-mod");
        let physical = PathBuf::from(r"C:\Users\Alice\AppData\Local\Packages\Simohara.potatoradar_k5yaxbazceb8w\LocalCache\Local\potato-radar-store\friends-mod");

        // 1. OS canonical path already pointing into LocalCache\Local is stripped of \\?\ and used directly.
        let got_canon = resolve_shell_path(
            logical,
            Some(PathBuf::from(format!(r"\\?\{}", physical.display()))),
            Some(local),
            Some("Simohara.potatoradar_k5yaxbazceb8w"),
            |_| false,
        );
        assert_eq!(got_canon, physical);

        // 2. When canonicalize still sees the virtual overlay, remap via PFN to physical LocalCache\Local if it exists.
        let got_pfn = resolve_shell_path(
            logical,
            Some(PathBuf::from(format!(r"\\?\{}", logical.display()))),
            Some(local),
            Some("Simohara.potatoradar_k5yaxbazceb8w"),
            |p| p == physical,
        );
        assert_eq!(got_pfn, physical);

        // 3. Unpackaged processes leave custom/temp paths untouched (only stripped of \\?\).
        let temp = Path::new(r"D:\tmp\friends-mod");
        assert_eq!(
            resolve_shell_path(temp, Some(PathBuf::from(r"\\?\D:\tmp\friends-mod")), Some(local), None, |_| false),
            temp
        );
    }
}
