//! `fmt`: the canonical form of a source file (`ADR-009`).

use obfusku_cli::{fmt_source, render_diagnostics};
use std::path::Path;
use std::process::ExitCode;

/// `fmt [--check] <file|project>`: prints the canonical form. With
/// `--check` it prints nothing and exits `1` when the file differs from it,
/// for use in CI and hooks.
pub(super) fn print(source: &str, is_check: bool) -> ExitCode {
    match fmt_source(source) {
        Ok(formatted) if is_check => {
            if formatted == source {
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "error: the file is not formatted; run 'obfusku fmt' to see the canonical form"
                );
                ExitCode::from(1)
            }
        }
        Ok(formatted) => {
            print!("{formatted}");
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            eprintln!("{}", render_diagnostics(source, &diagnostics));
            ExitCode::from(1)
        }
    }
}

/// `fmt --write <file>`: rewrites the file in canonical form, and only when
/// it differs, so an already-formatted file keeps its modification time.
pub(super) fn write(args: &[String]) -> ExitCode {
    let Some(path) = args.get(2) else {
        eprintln!("expected a file path, e.g. 'obfusku fmt --write program.obk'");
        return ExitCode::from(2);
    };
    let source = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("could not read '{path}': {e}");
            return ExitCode::from(2);
        }
    };
    match fmt_source(&source) {
        Ok(formatted) => {
            if formatted != source
                && let Err(e) = replace(Path::new(path), &formatted)
            {
                eprintln!("could not write '{path}': {e}");
                return ExitCode::from(2);
            }
            ExitCode::SUCCESS
        }
        Err(diagnostics) => {
            eprintln!("{}", render_diagnostics(&source, &diagnostics));
            ExitCode::from(1)
        }
    }
}

/// Writes a sibling file and renames it over `path`, so a failed write leaves
/// the source as it was.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    // Through a link, so the link survives.
    let target = path.canonicalize()?;
    let mut scratch = target.clone().into_os_string();
    scratch.push(format!(".{}.tmp", std::process::id()));
    let scratch = Path::new(&scratch);
    let written = std::fs::write(scratch, text)
        .and_then(|()| std::fs::metadata(&target))
        .and_then(|m| std::fs::set_permissions(scratch, m.permissions()))
        .and_then(|()| std::fs::rename(scratch, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(scratch);
    }
    written
}

// Its one test is about links and modes, which only Unix has.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn replacing_a_file_keeps_its_link_and_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("obk-fmt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (file, link) = (dir.join("a.obk"), dir.join("link.obk"));
        std::fs::write(&file, "old").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        replace(&link, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        assert!(link.symlink_metadata().unwrap().is_symlink());
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
