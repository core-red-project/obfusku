//! `obfusku.toml` (`ADR-020`, `ADR-029`): format `1` is the original
//! three-field marker, tolerant of unknown fields; format `2` adds the
//! project identity, explicit entry, bundle output, tests, capabilities
//! and dependencies, and rejects any key it does not define.

use crate::report::host_error::host_error;
use obfusku_diagnostics::Diagnostic;
use std::path::Path;
use std::sync::Arc;
use toml::{Table, Value};

/// File name that marks a project root.
pub const MANIFEST_FILE_NAME: &str = "obfusku.toml";
/// Manifest formats this CLI understands. A newer format is rejected with a
/// clear message instead of being half-read.
const SUPPORTED_FORMATS: [i64; 2] = [1, 2];

/// How the entry module is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryRef {
    /// A bare module name, found by a whole-tree filename search (`ADR-018`).
    Module(String),
    /// A path relative to the project root.
    Path(String),
}

/// Where `⌁↓⌬`-family natives may read and write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsAccess {
    /// No filesystem access.
    None,
    /// Only paths under the project root.
    Project,
    /// Paths under the current working directory.
    Cwd,
}

/// How far a program may reach over the network (`ADR-042`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetAccess {
    /// Not at all.
    None,
    /// Connecting out.
    Client,
    /// Connecting out and listening.
    All,
}

/// Which programs may be started (`ADR-043`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunAccess {
    /// None.
    None,
    /// Those named.
    Only(Arc<[String]>),
    /// Any.
    All,
}

/// What the program may use (`ADR-029`). Present means everything not
/// declared is denied; absent means everything is allowed.
// One flag per capability family is the manifest's own shape.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Console lines, standard streams and the terminal query.
    pub has_console: bool,
    /// Filesystem scope.
    pub fs: FsAccess,
    /// Environment variables.
    pub has_env: bool,
    /// Program arguments.
    pub has_args: bool,
    /// Wall clock, monotonic clock and sleeping.
    pub has_clock: bool,
    /// Random numbers.
    pub has_random: bool,
    /// Process exit.
    pub has_exit: bool,
    /// Network reach.
    pub net: NetAccess,
    /// Programs it may start.
    pub run: RunAccess,
}

/// The capability set a manifest's `[capabilities]` table declares.
impl Capabilities {
    /// Everything allowed; the meaning of an absent `[capabilities]` table.
    pub const ALL: Capabilities = Capabilities {
        has_console: true,
        fs: FsAccess::Project,
        has_env: true,
        has_args: true,
        has_clock: true,
        has_random: true,
        has_exit: true,
        net: NetAccess::All,
        run: RunAccess::All,
    };
}

/// The revision a git dependency tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRef {
    /// A tag name.
    Tag(String),
    /// A commit hash.
    Rev(String),
    /// A branch name.
    Branch(String),
}

/// A git dependency pins exactly one of `tag`, `rev` or `branch`; this type
/// makes "two at once" unrepresentable once parsed.
impl GitRef {
    /// The spelling stored in `obfusku.lock`.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            GitRef::Tag(t) => format!("tag:{t}"),
            GitRef::Rev(r) => format!("rev:{r}"),
            GitRef::Branch(b) => format!("branch:{b}"),
        }
    }

    /// The bare tag, revision or branch name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            GitRef::Tag(v) | GitRef::Rev(v) | GitRef::Branch(v) => v,
        }
    }
}

/// Where a dependency's sources live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencySource {
    /// A local directory, relative to the declaring project.
    Path(String),
    /// A git repository pinned by `reference`.
    Git {
        /// Clone URL.
        url: String,
        /// Tag, revision or branch to resolve.
        reference: GitRef,
    },
}

/// One `[dependencies]` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// Import name under which the package is visible.
    pub name: String,
    /// Where the package is found.
    pub source: DependencySource,
}

/// The `[project]` metadata table.
#[derive(Debug, Clone, Default)]
pub struct ProjectInfo {
    /// Project version.
    pub version: Option<String>,
    /// One-line description.
    pub description: Option<String>,
    /// SPDX license expression.
    pub license: Option<String>,
    /// Author names.
    pub authors: Vec<String>,
    /// Minimum Obfusku version, such as `>=1.1.0`; checked against this CLI.
    pub obfusku: Option<String>,
}

/// A validated `obfusku.toml`.
#[derive(Debug, Clone)]
pub struct Manifest {
    /// Manifest format number (`1` or `2`).
    pub format: i64,
    /// The entry module.
    pub entry: EntryRef,
    /// Project name, when declared.
    pub name: Option<String>,
    /// `[project]` metadata.
    pub project: ProjectInfo,
    /// Output path of `obfusku bundle`, relative to the project root.
    pub bundle_output: Option<String>,
    /// Glob patterns (`*` within a segment, `**` across them) naming test
    /// files under `[test] include`; empty means the default pattern.
    pub test_include: Vec<String>,
    /// Seconds one test file may run before it is killed.
    pub test_timeout_secs: Option<u64>,
    /// Declared capabilities; `None` allows everything.
    pub capabilities: Option<Capabilities>,
    /// Declared dependencies.
    pub dependencies: Vec<Dependency>,
}

/// The one phrasing of a manifest problem, shared with entry-point
/// resolution so both name the offending file the same way.
pub(super) fn invalid_manifest(path: &Path, message: impl std::fmt::Display) -> Diagnostic {
    host_error(format!("invalid manifest '{}': {message}", path.display()))
}

/// Levenshtein distance, used to suggest the key a user probably meant when
/// format 2 rejects an unknown one.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = (prev + usize::from(ca != *cb)).min(row[j] + 1).min(cur + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// Rejects a key not in `allowed`, suggesting the closest one.
fn check_keys(path: &Path, scope: &str, table: &Table, allowed: &[&str]) -> Result<(), Diagnostic> {
    for key in table.keys() {
        if allowed.contains(&key.as_str()) {
            continue;
        }
        let near = allowed
            .iter()
            .filter(|a| edit_distance(key, a) <= 2)
            .min_by_key(|a| edit_distance(key, a));
        let hint = near.map_or_else(
            || format!(" (allowed: {})", allowed.join(", ")),
            |n| format!(" — did you mean '{n}'?"),
        );
        let place = if scope.is_empty() {
            "at the top level".to_string()
        } else {
            format!("in [{scope}]")
        };
        return Err(invalid_manifest(
            path,
            format!("unknown key '{key}' {place}{hint}"),
        ));
    }
    Ok(())
}

/// An optional string-valued key; any other type is a manifest error.
fn string_field(
    path: &Path,
    scope: &str,
    t: &Table,
    key: &str,
) -> Result<Option<String>, Diagnostic> {
    match t.get(key) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(invalid_manifest(
            path,
            format!("'{key}' in [{scope}] must be a string"),
        )),
    }
}

/// A boolean key with a default when absent.
fn bool_field(path: &Path, t: &Table, key: &str, is_default: bool) -> Result<bool, Diagnostic> {
    match t.get(key) {
        None => Ok(is_default),
        Some(Value::Boolean(b)) => Ok(*b),
        Some(_) => Err(invalid_manifest(
            path,
            format!("'{key}' in [capabilities] must be true or false"),
        )),
    }
}

/// `v` as a table, or an error naming the section.
fn table_of<'a>(path: &Path, v: &'a Value, name: &str) -> Result<&'a Table, Diagnostic> {
    v.as_table()
        .ok_or_else(|| invalid_manifest(path, format!("'{name}' must be a table")))
}

/// A list-of-strings key; absent means empty.
fn string_list(path: &Path, scope: &str, t: &Table, key: &str) -> Result<Vec<String>, Diagnostic> {
    match t.get(key) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_str().map(str::to_string).ok_or_else(|| {
                    invalid_manifest(
                        path,
                        format!("'{key}' in [{scope}] must be a list of strings"),
                    )
                })
            })
            .collect(),
        Some(_) => Err(invalid_manifest(
            path,
            format!("'{key}' in [{scope}] must be a list of strings"),
        )),
    }
}

/// `X.Y[.Z]` as a comparable triple.
pub(crate) fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Checks `[project] obfusku` against this CLI's version, so a Project written
/// for a newer language fails early with a version message instead of an
/// obscure parse error later.
fn check_obfusku_version(path: &Path, requirement: &str) -> Result<(), Diagnostic> {
    let wanted = requirement.trim().trim_start_matches(">=").trim();
    let min = parse_version(wanted).ok_or_else(|| {
        invalid_manifest(
            path,
            format!("'obfusku' must be a version such as \">=1.1.0\", found '{requirement}'"),
        )
    })?;
    let running = env!("CARGO_PKG_VERSION");
    if parse_version(running).is_some_and(|have| have < min) {
        return Err(invalid_manifest(
            path,
            format!("this project requires obfusku {requirement}, but this binary is {running}"),
        ));
    }
    Ok(())
}

/// A dependency name: ASCII letters, digits, `_` and `-` only.
fn valid_dependency_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// One `[dependencies]` entry: a path, or a git source with exactly one of
/// `tag`/`rev`/`branch` (`ADR-029`).
fn parse_dependency(path: &Path, name: &str, v: &Value) -> Result<Dependency, Diagnostic> {
    if !valid_dependency_name(name) {
        return Err(invalid_manifest(
            path,
            format!("dependency name '{name}' may only use letters, digits, '_' and '-'"),
        ));
    }
    let table = v.as_table().ok_or_else(|| {
        invalid_manifest(
            path,
            format!("dependency '{name}' must be a table, e.g. {{ github = \"owner/repo\", tag = \"v1.0.0\" }}"),
        )
    })?;
    check_keys(
        path,
        &format!("dependencies.{name}"),
        table,
        &["path", "git", "github", "gitlab", "tag", "rev", "branch"],
    )?;
    let scope = format!("dependencies.{name}");
    let location = ["path", "git", "github", "gitlab"]
        .into_iter()
        .filter(|k| table.contains_key(*k))
        .collect::<Vec<_>>();
    let [kind] = location.as_slice() else {
        return Err(invalid_manifest(
            path,
            format!("dependency '{name}' needs exactly one of path, git, github or gitlab"),
        ));
    };
    let value = string_field(path, &scope, table, kind)?.unwrap_or_default();
    let refs: Vec<GitRef> = [
        ("tag", GitRef::Tag as fn(String) -> GitRef),
        ("rev", GitRef::Rev),
        ("branch", GitRef::Branch),
    ]
    .into_iter()
    .filter_map(|(k, make)| match table.get(k) {
        Some(Value::String(s)) => Some(make(s.clone())),
        _ => None,
    })
    .collect();
    if *kind == "path" {
        if !refs.is_empty() {
            return Err(invalid_manifest(
                path,
                format!("dependency '{name}' is a path; tag, rev and branch apply to git sources"),
            ));
        }
        return Ok(Dependency {
            name: name.to_string(),
            source: DependencySource::Path(value),
        });
    }
    let url = match *kind {
        "github" | "gitlab" => {
            if !valid_repo_slug(&value) {
                return Err(invalid_manifest(
                    path,
                    format!("dependency '{name}': '{value}' is not an 'owner/repo' path"),
                ));
            }
            let host = if *kind == "github" {
                "github.com"
            } else {
                "gitlab.com"
            };
            format!("https://{host}/{value}.git")
        }
        _ => {
            // A leading '-' would be read by git as an option (--upload-pack runs commands).
            if value.is_empty() || value.starts_with('-') || value.chars().any(char::is_control) {
                return Err(invalid_manifest(
                    path,
                    format!("dependency '{name}': '{value}' is not a valid git URL"),
                ));
            }
            value
        }
    };
    let [reference] = <[GitRef; 1]>::try_from(refs).map_err(|_| {
        invalid_manifest(
            path,
            format!("dependency '{name}' needs exactly one of tag, rev or branch"),
        )
    })?;
    Ok(Dependency {
        name: name.to_string(),
        source: DependencySource::Git { url, reference },
    })
}

/// `owner/name`, the shorthand for a GitHub repository. A leading `-` or a
/// `..` component is rejected so a slug can never be read as a git option
/// or climb out of the URL path.
fn valid_repo_slug(v: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    v.split_once('/').is_some_and(|(o, r)| {
        [o, r]
            .iter()
            .all(|p| !p.is_empty() && !p.starts_with('-') && *p != ".." && p.chars().all(ok))
    })
}

/// Reads the program list of `run`.
fn program_list(path: &Path, v: &Value) -> Result<Arc<[String]>, Diagnostic> {
    let names = v.as_array().and_then(|items| {
        items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
    });
    names.map(Arc::from).ok_or_else(|| {
        invalid_manifest(path, "'run' must be true, false or a list of program names")
    })
}

/// The `[capabilities]` table. Present means deny-by-default: every family
/// not listed is off (`ADR-029`).
fn parse_capabilities(path: &Path, t: &Table) -> Result<Capabilities, Diagnostic> {
    check_keys(
        path,
        "capabilities",
        t,
        &[
            "console", "fs", "env", "args", "clock", "random", "exit", "net", "run",
        ],
    )?;
    let fs = match t.get("fs") {
        None => FsAccess::None,
        Some(Value::String(s)) => match s.as_str() {
            "none" => FsAccess::None,
            "project" => FsAccess::Project,
            "cwd" => FsAccess::Cwd,
            other => {
                return Err(invalid_manifest(
                    path,
                    format!("'fs' must be \"none\", \"project\" or \"cwd\", found \"{other}\""),
                ));
            }
        },
        Some(_) => {
            return Err(invalid_manifest(
                path,
                "'fs' in [capabilities] must be a string",
            ));
        }
    };
    let net = match t.get("net") {
        None | Some(Value::Boolean(false)) => NetAccess::None,
        Some(Value::String(s)) if s == "client" => NetAccess::Client,
        Some(Value::String(s)) if s == "all" => NetAccess::All,
        Some(other) => {
            return Err(invalid_manifest(
                path,
                format!("'net' must be false, \"client\" or \"all\", found {other:?}"),
            ));
        }
    };
    let run = match t.get("run") {
        None | Some(Value::Boolean(false)) => RunAccess::None,
        Some(Value::Boolean(true)) => RunAccess::All,
        Some(v) => RunAccess::Only(program_list(path, v)?),
    };
    Ok(Capabilities {
        run,
        net,
        has_console: bool_field(path, t, "console", false)?,
        fs,
        has_env: bool_field(path, t, "env", false)?,
        has_args: bool_field(path, t, "args", false)?,
        has_clock: bool_field(path, t, "clock", false)?,
        has_random: bool_field(path, t, "random", false)?,
        has_exit: bool_field(path, t, "exit", false)?,
    })
}

/// A format `2` manifest. Unlike format `1`, unknown keys are errors: the
/// manifest gained meaning, so a typo must not silently do nothing.
fn parse_v2(path: &Path, table: &Table) -> Result<Manifest, Diagnostic> {
    check_keys(
        path,
        "",
        table,
        &[
            "format",
            "project",
            "entry",
            "bundle",
            "test",
            "capabilities",
            "dependencies",
        ],
    )?;

    let mut project = ProjectInfo::default();
    let mut name = None;
    if let Some(v) = table.get("project") {
        let t = table_of(path, v, "project")?;
        check_keys(
            path,
            "project",
            t,
            &[
                "name",
                "version",
                "description",
                "license",
                "authors",
                "obfusku",
            ],
        )?;
        name = string_field(path, "project", t, "name")?;
        project.version = string_field(path, "project", t, "version")?;
        if let Some(v) = &project.version
            && parse_version(v).is_none()
        {
            return Err(invalid_manifest(
                path,
                format!("'version' must look like 1.2.3, found '{v}'"),
            ));
        }
        project.description = string_field(path, "project", t, "description")?;
        project.license = string_field(path, "project", t, "license")?;
        project.authors = string_list(path, "project", t, "authors")?;
        project.obfusku = string_field(path, "project", t, "obfusku")?;
        if let Some(req) = &project.obfusku {
            check_obfusku_version(path, req)?;
        }
    }

    let entry = match table.get("entry") {
        Some(Value::String(s)) => EntryRef::Module(s.clone()),
        Some(Value::Table(t)) => {
            check_keys(path, "entry", t, &["module", "path"])?;
            match (
                string_field(path, "entry", t, "module")?,
                string_field(path, "entry", t, "path")?,
            ) {
                (Some(m), None) => EntryRef::Module(m),
                (None, Some(p)) => EntryRef::Path(p),
                _ => {
                    return Err(invalid_manifest(
                        path,
                        "[entry] needs exactly one of 'module' or 'path'",
                    ));
                }
            }
        }
        _ => {
            return Err(invalid_manifest(
                path,
                "missing 'entry' (a module name, or [entry] with module/path)",
            ));
        }
    };
    if let EntryRef::Module(m) = &entry
        && (m.contains('/')
            || m.contains('\\')
            || Path::new(m).extension().is_some_and(|e| e == "obk"))
    {
        return Err(invalid_manifest(
            path,
            format!("entry module '{m}' must be a bare name; use [entry] path = \"…\" for a file"),
        ));
    }

    let bundle_output = match table.get("bundle") {
        None => None,
        Some(v) => {
            let t = table_of(path, v, "bundle")?;
            check_keys(path, "bundle", t, &["output"])?;
            string_field(path, "bundle", t, "output")?
        }
    };
    let (test_include, test_timeout_secs) = match table.get("test") {
        None => (Vec::new(), None),
        Some(v) => {
            let t = table_of(path, v, "test")?;
            check_keys(path, "test", t, &["include", "timeout"])?;
            let timeout = match t.get("timeout") {
                None => None,
                Some(Value::Integer(n)) if *n > 0 => Some(n.unsigned_abs()),
                Some(_) => {
                    return Err(invalid_manifest(
                        path,
                        "'timeout' in [test] must be a positive number of seconds".to_string(),
                    ));
                }
            };
            (string_list(path, "test", t, "include")?, timeout)
        }
    };
    let capabilities = match table.get("capabilities") {
        None => None,
        Some(v) => Some(parse_capabilities(
            path,
            table_of(path, v, "capabilities")?,
        )?),
    };
    let mut dependencies = Vec::new();
    if let Some(v) = table.get("dependencies") {
        for (dep_name, spec) in table_of(path, v, "dependencies")? {
            dependencies.push(parse_dependency(path, dep_name, spec)?);
        }
    }

    Ok(Manifest {
        format: 2,
        entry,
        name,
        project,
        bundle_output,
        test_include,
        test_timeout_secs,
        capabilities,
        dependencies,
    })
}

/// Reads and validates `<root>/obfusku.toml`. Malformed TOML, a missing
/// or unsupported `format`, or a missing entry are all the same class of
/// error (`ADR-020`) — never silently treated as "no manifest."
pub fn load_manifest(root: &Path) -> Result<Manifest, Diagnostic> {
    let path = root.join(MANIFEST_FILE_NAME);
    let text = std::fs::read_to_string(&path)
        .map_err(|e| invalid_manifest(&path, format!("could not read: {e}")))?;
    parse_manifest(&path, &text)
}

/// [`load_manifest`] over text already in hand (a bundle's embedded copy);
/// `path` only labels diagnostics.
pub fn parse_manifest(path: &Path, text: &str) -> Result<Manifest, Diagnostic> {
    let table: Table =
        toml::from_str(text).map_err(|e| invalid_manifest(path, format!("malformed TOML: {e}")))?;
    let format = table
        .get("format")
        .and_then(Value::as_integer)
        .ok_or_else(|| invalid_manifest(path, "missing or non-integer 'format' field"))?;
    if !SUPPORTED_FORMATS.contains(&format) {
        return Err(invalid_manifest(
            path,
            format!(
                "unsupported manifest format {format} (this obfusku binary supports formats 1 and 2)"
            ),
        ));
    }
    if format == 2 {
        return parse_v2(path, &table);
    }
    // Format 1: tolerant of unknown fields (`ADR-020`).
    let entry = table
        .get("entry")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid_manifest(path, "missing or non-string 'entry' field"))?;
    Ok(Manifest {
        format,
        entry: EntryRef::Module(entry.to_string()),
        name: table
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string),
        project: ProjectInfo::default(),
        bundle_output: None,
        test_include: Vec::new(),
        test_timeout_secs: None,
        capabilities: None,
        dependencies: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn load(text: &str) -> Result<Manifest, Diagnostic> {
        let dir = std::env::temp_dir().join(format!(
            "obk-manifest-{}-{}",
            std::process::id(),
            text.len() + text.bytes().map(usize::from).sum::<usize>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE_NAME), text).unwrap();
        let out = load_manifest(&dir);
        let _ = std::fs::remove_dir_all(PathBuf::from(&dir));
        out
    }

    #[test]
    fn git_urls_that_git_would_read_as_options_are_rejected() {
        for bad in [
            "x = { git = \"--upload-pack=touch /tmp/p\", tag = \"v1\" }",
            "x = { github = \"../evil\", tag = \"v1\" }",
            "x = { github = \"-o/r\", tag = \"v1\" }",
        ] {
            let text = format!("format = 2\nentry = \"m\"\n[dependencies]\n{bad}\n");
            assert!(load(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn format_one_stays_tolerant() {
        let m = load("format = 1\nentry = \"main\"\nwhatever = true\n").unwrap();
        assert_eq!(m.entry, EntryRef::Module("main".into()));
    }

    #[test]
    fn format_two_rejects_unknown_keys_with_a_suggestion() {
        let e = load("format = 2\nentrty = \"main\"\n").unwrap_err();
        assert!(e.message.contains("did you mean"), "{}", e.message);
        let e = load("format = 2\nentry = \"main\"\n[bundle]\noutptu = \"x\"\n").unwrap_err();
        assert!(e.message.contains("output"), "{}", e.message);
    }

    #[test]
    fn format_two_full_example_parses() {
        let m = load(
            "format = 2\n[project]\nname = \"ouro\"\nversion = \"0.1.0\"\nobfusku = \">=1.0\"\n\
             [entry]\npath = \"src/main.obk\"\n[bundle]\noutput = \"ouro\"\n\
             [capabilities]\nconsole = true\nfs = \"cwd\"\nargs = true\n\
             [dependencies]\nutils = { github = \"o/r\", tag = \"v1\" }\nloc = { path = \"../loc\" }\n",
        )
        .unwrap();
        assert_eq!(m.name.as_deref(), Some("ouro"));
        assert_eq!(m.entry, EntryRef::Path("src/main.obk".into()));
        let caps = m.capabilities.unwrap();
        assert!(caps.has_console && caps.has_args && !caps.has_env);
        assert_eq!(caps.fs, FsAccess::Cwd);
        assert_eq!(m.dependencies.len(), 2);
    }

    #[test]
    fn a_dependency_needs_one_location_and_one_reference() {
        assert!(
            load("format = 2\nentry = \"m\"\n[dependencies]\nx = { github = \"o/r\" }\n").is_err()
        );
        assert!(
            load("format = 2\nentry = \"m\"\n[dependencies]\nx = { path = \"a\", git = \"u\", tag = \"v\" }\n")
                .is_err()
        );
    }

    #[test]
    fn a_too_new_interpreter_requirement_is_refused() {
        let e = load("format = 2\nentry = \"m\"\n[project]\nobfusku = \">=99.0\"\n").unwrap_err();
        assert!(e.message.contains("requires obfusku"), "{}", e.message);
    }

    #[test]
    fn versions_compare_as_triples() {
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert!(parse_version("1.x").is_none());
    }
}
