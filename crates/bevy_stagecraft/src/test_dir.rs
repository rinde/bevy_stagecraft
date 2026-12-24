//! Scratch directories for tests; `tests/common` includes this file too.

#![allow(unreachable_pub, reason = "shared by the crate's tests")]

use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

/// Named after the process, so that two runs do not share it, and removed on drop.
pub struct TestDir(PathBuf);

impl TestDir {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "bevy_stagecraft-test-{}-{name}",
            std::process::id()
        ));
        drop(fs::remove_dir_all(&dir));
        #[expect(clippy::expect_used, reason = "tests may panic")]
        fs::create_dir_all(&dir).expect("a temp directory");
        Self(dir)
    }
}

impl core::ops::Deref for TestDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

impl AsRef<Path> for TestDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<OsStr> for TestDir {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}
