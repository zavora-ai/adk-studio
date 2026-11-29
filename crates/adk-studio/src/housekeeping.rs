//! Keeping Studio's caches from growing without bound.
//!
//! Studio builds a native target for every project revision it runs, and each
//! live run keeps its own copy of that binary. Both are removed when things end
//! cleanly; a crash, a killed server or a long-lived cache leaves them behind.
//! This sweep runs when the local host starts and removes what is old enough
//! that nothing can still be using it. Age, not ownership, is the test, because
//! two Studio servers (two editor windows) share these folders.

use std::path::Path;
use std::time::{Duration, SystemTime};

/// A run's files are stale after this long: no run lasts a day unattended
/// without touching them.
const RUN_FILE_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// A cached build is rebuilt on demand, so a week unused is long enough.
const BUILD_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Builds kept per emitter version whatever their age. Every saved revision
/// that is run gets its own build of some 40 MB; an afternoon of editing and
/// running would otherwise leave gigabytes behind inside the week.
const MAX_BUILDS: usize = 12;

/// What a sweep removed, for the log line.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub entries: usize,
    pub bytes: u64,
}

fn older_than(path: &Path, age: Duration, now: SystemTime) -> bool {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| now.duration_since(modified).ok())
        .is_some_and(|elapsed| elapsed > age)
}

fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| size_of(&entry.path()))
                .sum()
        })
        .unwrap_or(0)
}

fn remove(path: &Path, swept: &mut Swept) {
    let bytes = size_of(path);
    let removed = if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    if removed.is_ok() {
        swept.entries += 1;
        swept.bytes += bytes;
    }
}

/// Remove entries of `dir` older than `age` for which `wanted` holds.
fn sweep_dir(
    dir: &Path,
    age: Duration,
    now: SystemTime,
    wanted: impl Fn(&str) -> bool,
    swept: &mut Swept,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        if wanted(&name.to_string_lossy()) && older_than(&entry.path(), age, now) {
            remove(&entry.path(), swept);
        }
    }
}

/// Keep the `keep` most recently modified entries of `dir` and remove the rest.
fn keep_newest(dir: &Path, keep: usize, swept: &mut Swept) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dated = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let modified = entry.metadata().and_then(|meta| meta.modified()).ok()?;
            Some((modified, entry.path()))
        })
        .collect::<Vec<_>>();
    dated.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    for (_, path) in dated.into_iter().skip(keep) {
        remove(&path, swept);
    }
}

/// Sweep the run folder and the build cache as of `now`.
pub fn sweep_at(run_root: &Path, build_cache: &Path, now: SystemTime) -> Swept {
    let mut swept = Swept::default();
    // Run folders are per workspace; each holds run targets and snapshots.
    if let Ok(workspaces) = std::fs::read_dir(run_root) {
        for workspace in workspaces.filter_map(Result::ok) {
            sweep_dir(
                &workspace.path(),
                RUN_FILE_MAX_AGE,
                now,
                |_| true,
                &mut swept,
            );
        }
    }
    if let Ok(entries) = std::fs::read_dir(build_cache) {
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if name == crate::native_target::SHARED_TARGET_DIR {
                continue;
            }
            if name.starts_with("cargo-target-") {
                // A shared target directory from older build flags.
                if older_than(&path, RUN_FILE_MAX_AGE, now) {
                    remove(&path, &mut swept);
                }
            } else if name != crate::target_capabilities::NATIVE_EMITTER_VERSION
                && older_than(&path, RUN_FILE_MAX_AGE, now)
            {
                // Builds from an earlier emitter, which this Studio never
                // runs again. A day unused also spares a window still
                // running an older Studio.
                remove(&path, &mut swept);
            } else {
                // One folder per emitter version, holding one build each.
                sweep_dir(&path, BUILD_MAX_AGE, now, |_| true, &mut swept);
                keep_newest(&path, MAX_BUILDS, &mut swept);
            }
        }
    }
    swept
}

/// Sweep in the background; a slow disk must not delay the server starting.
pub fn sweep_in_background() {
    let run_root = crate::local_run::run_root_base();
    let build_cache = crate::native_target::build_cache_root();
    // Quiet on purpose: every command opens the workspace, and a line about
    // cache files on each `adk-studio run` or `test` is noise to the person
    // at the terminal. The cache manages itself.
    std::thread::spawn(move || {
        let _ = sweep_at(&run_root, &build_cache, SystemTime::now());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "adk-studio-sweep-{}",
            uuid::Uuid::now_v7().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_newest_builds_are_kept() {
        let root = scratch();
        let builds = root
            .join("cache")
            .join(crate::target_capabilities::NATIVE_EMITTER_VERSION);
        std::fs::create_dir_all(&builds).unwrap();
        for index in 0..(MAX_BUILDS + 3) {
            let build = builds.join(format!("snapshot-{index:02}"));
            std::fs::create_dir_all(&build).unwrap();
            std::fs::write(build.join("bin"), b"x").unwrap();
            let when = SystemTime::now() - Duration::from_secs(1000 - index as u64 * 10);
            std::fs::File::open(&build).unwrap().set_modified(when).unwrap();
        }
        let swept = sweep_at(&root.join("runs"), &root.join("cache"), SystemTime::now());
        assert_eq!(swept.entries, 3);
        let mut left = std::fs::read_dir(&builds)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        left.sort();
        assert_eq!(left.len(), MAX_BUILDS);
        assert_eq!(left[0], "snapshot-03", "the three oldest went");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_earlier_emitter_goes_once_unused_for_a_day() {
        let root = scratch();
        let cache = root.join("cache");
        let earlier = cache.join("native-action-core-v1");
        let current = cache.join(crate::target_capabilities::NATIVE_EMITTER_VERSION);
        for dir in [&earlier, &current] {
            std::fs::create_dir_all(dir.join("snapshot")).unwrap();
            std::fs::write(dir.join("snapshot/bin"), b"x").unwrap();
        }
        let later = SystemTime::now() + Duration::from_secs(2 * 24 * 60 * 60);
        // Both are two days unused: the earlier emitter's folder goes whole,
        // the current one's build stays until it is a week old.
        sweep_at(&root.join("runs"), &cache, later);
        assert!(!earlier.exists());
        assert!(current.join("snapshot/bin").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn only_what_is_old_enough_goes() {
        let root = scratch();
        let runs = root.join("runs/workspace");
        let builds = root
            .join("cache")
            .join(crate::target_capabilities::NATIVE_EMITTER_VERSION);
        let shared = root
            .join("cache")
            .join(crate::native_target::SHARED_TARGET_DIR);
        let old_shared = root.join("cache/cargo-target-native-old");
        for dir in [&runs, &builds, &shared, &old_shared] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(runs.join("adk-studio-run-target-1"), vec![0_u8; 2048]).unwrap();
        std::fs::create_dir_all(builds.join("snapshot-a")).unwrap();
        std::fs::write(builds.join("snapshot-a/bin"), vec![0_u8; 4096]).unwrap();
        std::fs::write(shared.join("dep.rlib"), b"keep").unwrap();
        std::fs::write(old_shared.join("dep.rlib"), b"drop").unwrap();

        // Just written: nothing is old enough.
        let now = SystemTime::now();
        assert_eq!(
            sweep_at(&root.join("runs"), &root.join("cache"), now),
            Swept::default()
        );

        // Two days on: run files and the old shared target go; a build stays.
        let later = now + Duration::from_secs(2 * 24 * 60 * 60);
        let swept = sweep_at(&root.join("runs"), &root.join("cache"), later);
        assert_eq!(swept.entries, 2);
        assert!(swept.bytes >= 2048);
        assert!(!runs.join("adk-studio-run-target-1").exists());
        assert!(!old_shared.exists());
        assert!(builds.join("snapshot-a/bin").exists());

        // Eight days on: the build goes too. The live shared target never does.
        let much_later = now + Duration::from_secs(8 * 24 * 60 * 60);
        let swept = sweep_at(&root.join("runs"), &root.join("cache"), much_later);
        assert_eq!(swept.entries, 1);
        assert!(!builds.join("snapshot-a").exists());
        assert!(shared.join("dep.rlib").exists());
        let _ = std::fs::remove_dir_all(root);
    }
}
