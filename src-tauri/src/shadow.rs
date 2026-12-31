//! Windows snapshots (Volume Shadow Copy) for copying files that are in use.
//!
//! Creating a snapshot needs administrator rights, which the app must not have. A
//! small helper service does only that: the user approves its installation once, and
//! it runs from Program Files so that other programs cannot replace it.
//!
//! The app connects to the helper's named pipe and asks for one drive. The snapshot
//! exists for exactly as long as that connection stays open, so it is removed when a
//! backup finishes, is cancelled, or crashes.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

const DEVICE_PREFIX: &str = r"\\?\GLOBALROOT\Device\HarddiskVolumeShadowCopy";

/// A live snapshot of one drive. Dropping it releases the snapshot.
pub struct Shadow {
    device: String,
    _connection: Option<std::fs::File>,
}

impl Shadow {
    fn new(device: &str, connection: Option<std::fs::File>) -> Result<Self, String> {
        let number = device.strip_prefix(DEVICE_PREFIX).unwrap_or("");
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err("the snapshot helper returned an unexpected location".to_string());
        }
        Ok(Self {
            device: device.to_string(),
            _connection: connection,
        })
    }

    /// The root folder of the drive as it was when the snapshot was made.
    pub fn root(&self) -> PathBuf {
        PathBuf::from(format!("{}\\", self.device))
    }
}

/// Splits `C:\Data\Pastel` into its drive letter and the path below the drive.
fn split_drive(source: &str) -> Option<(char, String)> {
    let bytes = source.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    if !matches!(bytes[2], b'\\' | b'/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in source[3..].split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => return None,
            p => parts.push(p),
        }
    }
    Some((bytes[0].to_ascii_uppercase() as char, parts.join("\\")))
}

/// Where a backup reads its sources from: snapshots where available, else the live files.
#[derive(Default)]
pub struct SourceView {
    shadows: BTreeMap<char, Shadow>,
}

impl SourceView {
    /// Makes one snapshot per drive used by `sources`. Sources that cannot use a
    /// snapshot are read directly, with a warning explaining why.
    pub fn open(
        sources: &[String],
        acquire: impl Fn(char) -> Result<Shadow, String>,
    ) -> (Self, Vec<String>) {
        let mut view = Self::default();
        let mut warnings = Vec::new();
        let mut failed = Vec::new();
        for source in sources {
            let Some((drive, _)) = split_drive(source) else {
                warnings.push(format!(
                    "No Windows snapshot for {source}: snapshots only work for folders on this \
                     PC's own drives. Its files were copied directly, so files in use may be \
                     missing or inconsistent."
                ));
                continue;
            };
            if view.shadows.contains_key(&drive) || failed.contains(&drive) {
                continue;
            }
            match acquire(drive) {
                Ok(shadow) => {
                    view.shadows.insert(drive, shadow);
                }
                Err(reason) => {
                    failed.push(drive);
                    warnings.push(format!(
                        "No Windows snapshot for drive {drive}: {reason}. Its files were copied \
                         directly, so files in use may be missing or inconsistent."
                    ));
                }
            }
        }
        (view, warnings)
    }

    /// The path to read `source` from.
    pub fn resolve(&self, source: &str) -> PathBuf {
        split_drive(source)
            .and_then(|(drive, rest)| {
                let shadow = self.shadows.get(&drive)?;
                Some(PathBuf::from(format!("{}\\{rest}", shadow.device)))
            })
            .unwrap_or_else(|| PathBuf::from(source))
    }
}

/// True for a path inside a snapshot, where files cannot come and go.
pub fn is_shadow_path(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(_)))
        && path.to_string_lossy().starts_with(DEVICE_PREFIX)
}

#[cfg(not(windows))]
mod imp {
    use super::Shadow;
    const UNSUPPORTED: &str = "Windows snapshots are only available on Windows";

    pub fn acquire(_drive: char) -> Result<Shadow, String> {
        Err(UNSUPPORTED.to_string())
    }
    pub fn is_installed() -> bool {
        false
    }
    pub fn request_install() -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }
    pub fn request_remove() -> Result<(), String> {
        Err(UNSUPPORTED.to_string())
    }
    pub fn handle_helper_args() -> Option<i32> {
        None
    }
}

#[cfg(windows)]
#[path = "shadow_windows.rs"]
mod imp;

pub use imp::{acquire, handle_helper_args, is_installed, request_install, request_remove};

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(drive: char) -> Result<Shadow, String> {
        match drive {
            'C' => Shadow::new(&format!("{DEVICE_PREFIX}7"), None),
            _ => Err("test failure".to_string()),
        }
    }

    #[test]
    fn splits_drive_paths() {
        assert_eq!(split_drive(r"c:\Data\Pastel\"), Some(('C', r"Data\Pastel".into())));
        assert_eq!(split_drive("D:/a//b"), Some(('D', r"a\b".into())));
        assert_eq!(split_drive(r"C:\"), Some(('C', String::new())));
        for other in [r"\\server\share\x", "C:", "C:relative", r"C:\a\..\b", "é:\\x", ""] {
            assert_eq!(split_drive(other), None, "{other}");
        }
    }

    #[test]
    fn maps_sources_and_warns_once_per_problem() {
        let sources: Vec<String> = [r"C:\Data", r"c:\", r"E:\one", r"E:\two", r"\\nas\share"]
            .map(String::from)
            .to_vec();
        let (view, warnings) = SourceView::open(&sources, fake);
        assert_eq!(
            view.resolve(r"C:\Data"),
            PathBuf::from(format!(r"{DEVICE_PREFIX}7\Data"))
        );
        assert_eq!(view.resolve(r"c:\"), PathBuf::from(format!(r"{DEVICE_PREFIX}7\")));
        assert_eq!(view.resolve(r"E:\one"), PathBuf::from(r"E:\one"));
        assert_eq!(view.resolve(r"\\nas\share"), PathBuf::from(r"\\nas\share"));
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("drive E: test failure"), "{warnings:?}");
    }

    #[test]
    fn rejects_unexpected_snapshot_locations() {
        for bad in [r"C:\evil", DEVICE_PREFIX, &format!(r"{DEVICE_PREFIX}7\..\x")] {
            assert!(Shadow::new(bad, None).is_err(), "{bad}");
        }
    }
}
