//! The tests' folders under the system temp folder, gone when the test ends.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A new folder of its own, removed with everything in it on drop, also when
/// the test fails. Derefs to the folder, or to the path it was made to hold.
/// Keep it in a variable while the files are wanted: a temporary is gone at
/// the end of its statement.
#[must_use]
pub(crate) struct TempDir {
    root: PathBuf,
    path: PathBuf,
}

impl TempDir {
    pub(crate) fn new() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        loop {
            let root = std::env::temp_dir().join(format!(
                "shard-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            // `create_dir` refuses a folder that's there, so what drop
            // removes is only ever what was made here.
            match std::fs::create_dir(&root) {
                Ok(()) => {
                    let path = root.clone();
                    return Self { root, path };
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => panic!("{}: {e}", root.display()),
            }
        }
    }

    /// A new folder, standing for the path `name` inside it. Nothing is
    /// made at that path.
    pub(crate) fn holding(name: &str) -> Self {
        let mut dir = Self::new();
        dir.path.push(name);
        dir
    }
}

impl std::ops::Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_temp_folder_is_its_own_and_goes_when_dropped() {
    let (a, b) = (TempDir::new(), TempDir::holding("x.shard"));
    let (first, second) = (a.to_path_buf(), b.parent().unwrap().to_path_buf());
    assert!(first.is_dir() && second.is_dir());
    assert_ne!(first, second);
    assert!(!b.exists(), "only the folder is made");
    std::fs::write(a.join("kept"), "x").unwrap();
    drop(a);
    assert!(!first.exists() && second.is_dir());
    drop(b);
    assert!(!second.exists());
}
