//! Finding external programs the way a shell does.

use std::path::{Path, PathBuf};

/// The program to launch for `name`.
///
/// Windows launches only `.exe` files by bare name, while the Azure and Google Cloud CLIs are
/// `.cmd` scripts there, so those are looked up in `PATH`. Elsewhere the system does the lookup.
pub(crate) fn resolve(name: &str) -> PathBuf {
    if cfg!(windows)
        && let Some(path) = find_in(name, &path_dirs(), &["exe", "cmd", "bat"])
    {
        return path;
    }
    PathBuf::from(name)
}

/// Whether running `name` as it is would find a program.
pub(crate) fn is_on_path(name: &str) -> bool {
    let extension = if cfg!(windows) { "exe" } else { "" };
    find_in(name, &path_dirs(), &[extension]).is_some()
}

fn path_dirs() -> Vec<PathBuf> {
    std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default()
}

/// The first `name.extension` in `dirs`. An empty extension means the bare name.
fn find_in(name: &str, dirs: &[PathBuf], extensions: &[&str]) -> Option<PathBuf> {
    dirs.iter().find_map(|dir| {
        extensions
            .iter()
            .map(|extension| match *extension {
                "" => dir.join(name),
                extension => dir.join(format!("{name}.{extension}")),
            })
            .find(|path| is_program(path))
    })
}

#[cfg(unix)]
fn is_program(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_program(path: &Path) -> bool {
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(path: &Path) {
        std::fs::write(path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn finds_by_extension_in_path_order() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        program(&first.path().join("az"));
        program(&first.path().join("az.cmd"));
        program(&second.path().join("az.exe"));
        let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];

        // On Windows the bare file is a shell script that cannot be launched.
        let found = find_in("az", &dirs, &["exe", "cmd"]);
        assert_eq!(found, Some(first.path().join("az.cmd")));
        let found = find_in("az", &dirs, &["exe"]);
        assert_eq!(found, Some(second.path().join("az.exe")));
        let found = find_in("az", &dirs, &[""]);
        assert_eq!(found, Some(first.path().join("az")));
        assert_eq!(find_in("gcloud", &dirs, &["exe", "cmd"]), None);
    }

    #[test]
    fn an_unknown_program_keeps_its_name_for_the_error() {
        assert_eq!(
            resolve("no-such-program-ailloy"),
            PathBuf::from("no-such-program-ailloy")
        );
    }
}
