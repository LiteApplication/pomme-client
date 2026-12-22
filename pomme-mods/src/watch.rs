//! Watching a mods folder for packages that changed.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// How long a package must stay unchanged before it counts as changed: a
/// build writes its files one after another.
pub const QUIET_PERIOD: Duration = Duration::from_millis(400);

/// Reports the folders and zip files of a mods folder that changed.
pub struct PackageWatcher {
    dir: PathBuf,
    quiet: Duration,
    events: Receiver<notify::Result<Event>>,
    pending: BTreeMap<PathBuf, Instant>,
    _watcher: RecommendedWatcher,
}

impl PackageWatcher {
    /// Starts watching `dir`, which must exist.
    pub fn new(dir: &Path, quiet: Duration) -> notify::Result<Self> {
        let (sender, events) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(sender)?;
        watcher.watch(dir, RecursiveMode::Recursive)?;
        Ok(Self {
            dir: dir.to_owned(),
            quiet,
            events,
            pending: BTreeMap::new(),
            _watcher: watcher,
        })
    }

    /// The packages that changed and have been quiet for the quiet period, as
    /// the paths `discover` gives them: `<dir>/<name>`.
    pub fn poll(&mut self) -> Vec<PathBuf> {
        let now = Instant::now();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
                    for path in &event.paths {
                        if let Some(entry) = self.entry_of(path) {
                            self.pending.insert(entry, now);
                        }
                    }
                }
                Ok(_) => {}
                Err(error) => tracing::warn!("The mods folder watcher failed: {error}"),
            }
        }
        let quiet = self.quiet;
        let settled: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, last)| now.duration_since(**last) >= quiet)
            .map(|(entry, _)| entry.clone())
            .collect();
        for entry in &settled {
            self.pending.remove(entry);
        }
        settled
    }

    fn entry_of(&self, path: &Path) -> Option<PathBuf> {
        let relative = path.strip_prefix(&self.dir).ok()?;
        match relative.components().next()? {
            Component::Normal(name) => Some(self.dir.join(name)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::thread::sleep;

    use super::*;

    const QUIET: Duration = Duration::from_millis(300);
    const LIMIT: Duration = Duration::from_secs(10);

    fn settled(watcher: &mut PackageWatcher) -> Vec<PathBuf> {
        let started = Instant::now();
        loop {
            let found = watcher.poll();
            if !found.is_empty() || started.elapsed() > LIMIT {
                return found;
            }
            sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_saved_file_reports_its_package_once_it_has_been_quiet() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("demo");
        fs::create_dir_all(package.join("assets")).unwrap();
        let mut watcher = PackageWatcher::new(dir.path(), QUIET).unwrap();
        fs::write(package.join("assets/a.txt"), "one").unwrap();
        let written = Instant::now();
        assert_eq!(settled(&mut watcher), std::slice::from_ref(&package));
        assert!(written.elapsed() >= QUIET);
        sleep(QUIET * 2);
        assert!(watcher.poll().is_empty());
        fs::write(package.join("assets/a.txt"), "two").unwrap();
        assert_eq!(settled(&mut watcher), [package]);
    }

    #[test]
    fn a_package_replaced_whole_is_one_change_and_each_package_is_reported_apart() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        fs::create_dir_all(&first).unwrap();
        fs::create_dir_all(&second).unwrap();
        let mut watcher = PackageWatcher::new(dir.path(), QUIET).unwrap();
        fs::remove_dir_all(&first).unwrap();
        fs::create_dir_all(first.join("assets")).unwrap();
        fs::write(first.join("pomme.mod.json"), "{}").unwrap();
        fs::write(second.join("pomme.mod.json"), "{}").unwrap();
        let mut found = settled(&mut watcher);
        while found.len() < 2 {
            let more = settled(&mut watcher);
            if more.is_empty() {
                break;
            }
            found.extend(more);
        }
        found.sort();
        assert_eq!(found, [first, second]);
    }

    #[test]
    fn a_path_outside_the_folder_is_no_package() {
        let dir = tempfile::tempdir().unwrap();
        let watcher = PackageWatcher::new(dir.path(), QUIET).unwrap();
        assert_eq!(watcher.entry_of(Path::new("/elsewhere/x")), None);
        assert_eq!(watcher.entry_of(dir.path()), None);
        assert_eq!(
            watcher.entry_of(&dir.path().join("a/b/c")),
            Some(dir.path().join("a"))
        );
    }
}
