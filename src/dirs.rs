//! Where a user's files are.
use std::{env, path::PathBuf};

/// The folder the first of these variables names, or else `fallback` in the home folder. Relative paths do not count, as the XDG rules say.
pub(crate) fn base(names: &[&str], fallback: &str) -> Option<PathBuf> {
    names
        .iter()
        .filter_map(env::var_os)
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(fallback)))
}

/// Folders with shared files such as icons and themes, the user's own first.
pub(crate) fn data() -> Vec<PathBuf> {
    let dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    base(&["XDG_DATA_HOME"], ".local/share")
        .into_iter()
        .chain(env::split_paths(&dirs).filter(|p| p.is_absolute()))
        .collect()
}

/// A folder for one test, removed when it ends.
#[cfg(test)]
pub(crate) struct Tree(PathBuf);

#[cfg(test)]
impl Tree {
    pub(crate) fn new(label: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = env::temp_dir().join(format!("rougarou-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
#[cfg(test)]
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[cfg(test)]
impl std::ops::Deref for Tree {
    type Target = std::path::Path;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
#[cfg(test)]
impl AsRef<std::path::Path> for Tree {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}
