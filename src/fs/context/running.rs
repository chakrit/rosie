//! The programs running when a context first checks a delete: every file a process has
//! mapped as program text, from one snapshot per context: `lsof` on macOS, each process's
//! `/proc/<pid>/maps` on Linux (`docs/spec/safety.md#running-processes`,
//! `docs/decisions/2026-10-04-running-check-in-fs-layer.md`).
//!
//! Both report the kernel's path for each mapped file, so a program launched by a bare
//! name, through a symlink, or under a rewritten process title is still found.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};

use crate::fs::backend::{Backend, FileKind, Metadata, SystemArgv, SystemTool};

/// `lsof -nP -d txt -F pn`: program text and mapped files only, as `p<pid>` and
/// `n<path>` fields, with no name or port lookups.
pub fn running_argv() -> SystemArgv {
    SystemTool::LSOF
        .argv()
        .arg("-nP")
        .arg("-d")
        .arg("txt")
        .arg("-F")
        .arg("pn")
}

/// The running programs on Linux, from the maps of every process `/proc` lists. A
/// process that ended since the listing, or whose maps rosie may not read, is passed
/// over: the check sees what the deleting identity may see
/// (`docs/spec/safety.md#fs-interaction-layer`). Any other failure, `/proc` not mounted
/// included, fails the snapshot.
pub(super) struct ProcSnapshot<'b, B: Backend> {
    pub(super) backend: &'b B,
}

impl<B: Backend> ProcSnapshot<'_, B> {
    pub(super) fn read(&self) -> Result<Running, String> {
        let proc = Path::new(PROC);
        self.require_mounted(proc)?;

        let entries = self
            .backend
            .read_dir(proc)
            .map_err(|error| format!("cannot list {}: {error}", proc.display()))?;
        let pids = entries.iter().filter_map(|entry| pid_of(&entry.name));
        let maps: Vec<(u32, Vec<u8>)> = pids
            .map(|pid| self.maps(pid).map(|text| (pid, text)))
            .collect::<Result<_, _>>()?;

        Running::parse_maps(maps.iter().map(|(pid, text)| (*pid, text.as_slice())))
    }

    fn maps(&self, pid: u32) -> Result<Vec<u8>, String> {
        let path = maps_path(pid);
        match self.backend.read_file(&path) {
            Ok(text) => Ok(text),
            Err(error) if hidden(&error) => Ok(Vec::new()),
            Err(error) => Err(format!("cannot read {}: {error}", path.display())),
        }
    }

    /// A mounted proc filesystem has the `self` link; anything else at `/proc` lists no
    /// process rosie can trust.
    fn require_mounted(&self, proc: &Path) -> Result<(), String> {
        let link = proc.join("self");
        match self.backend.lstat(&link) {
            Ok(Metadata {
                kind: FileKind::Symlink,
                ..
            }) => Ok(()),
            Ok(_) => Err(not_mounted(proc)),
            Err(error) if error.kind() == ErrorKind::NotFound => Err(not_mounted(proc)),
            Err(error) => Err(format!("cannot inspect {}: {error}", link.display())),
        }
    }
}

/// A process with a file mapped as program text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Program {
    pub(super) pid: u32,
    pub(super) path: PathBuf,
}

/// Every mapped program file of the snapshot, by path, with one process that maps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Running {
    programs: BTreeMap<PathBuf, u32>,
}

impl Running {
    /// Parses `lsof -F pn` output: a `p` line starts each process, an `n` line names one
    /// of its files, and the `f` line lsof adds before each file is passed over. Any
    /// other line fails the parse, so output rosie does not understand never reads as
    /// "nothing runs".
    pub fn parse_lsof(text: &[u8]) -> Result<Running, String> {
        let mut programs = BTreeMap::new();
        let mut pid = None;
        for line in text.split(|&byte| byte == b'\n') {
            match line.split_first() {
                None => {}
                Some((b'p', digits)) => pid = Some(parse_pid(digits)?),
                Some((b'f', _)) => {}
                Some((b'n', bytes)) => {
                    let Some(owner) = pid else {
                        return Err(unreadable_lsof(line));
                    };
                    let path = PathBuf::from(OsStr::from_bytes(bytes));
                    programs.entry(path).or_insert(owner);
                }
                Some(_) => return Err(unreadable_lsof(line)),
            }
        }
        Ok(Running { programs })
    }

    /// Reads each process's `/proc/<pid>/maps`: every executable mapping of a file is
    /// program text. A line that does not read as a mapping fails the parse, as with
    /// `lsof`.
    pub fn parse_maps<'t>(
        maps: impl IntoIterator<Item = (u32, &'t [u8])>,
    ) -> Result<Running, String> {
        let mut programs = BTreeMap::new();
        for (pid, text) in maps {
            let lines = text.split(|&byte| byte == b'\n').filter(|line| !line.is_empty());
            for line in lines {
                let mapping = Mapping::parse(line).ok_or_else(|| unreadable_maps(pid, line))?;
                for path in mapping.programs() {
                    programs.entry(path).or_insert(pid);
                }
            }
        }
        Ok(Running { programs })
    }

    /// A program whose file is `path` or lies inside it, compared component by
    /// component. Paths inside `path` sort right after it, so only the first one at or
    /// after it can match.
    pub fn inside(&self, path: &Path) -> Option<Program> {
        let (program, pid) = self.programs.range(path.to_path_buf()..).next()?;
        program.starts_with(path).then(|| Program {
            pid: *pid,
            path: program.clone(),
        })
    }
}

// reading /proc

/// The folder whose numbered entries are the running processes on Linux.
const PROC: &str = "/proc";

/// `ESRCH`: the process ended while its maps were read.
const ESRCH: i32 = 3;

/// Whether a failed read of a process's maps means the process ended or rosie may not
/// inspect it.
fn hidden(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied)
        || error.raw_os_error() == Some(ESRCH)
}

fn not_mounted(proc: &Path) -> String {
    format!("{} is not a mounted proc filesystem", proc.display())
}

/// The file listing one Linux process's memory mappings.
fn maps_path(pid: u32) -> PathBuf {
    Path::new(PROC).join(pid.to_string()).join("maps")
}

/// The pid a `/proc` entry names, if it names a process.
fn pid_of(name: &OsStr) -> Option<u32> {
    let text = name.to_str()?;
    match text.bytes().all(|byte| byte.is_ascii_digit()) {
        true => text.parse().ok(),
        false => None,
    }
}

// parsing maps

/// One line of a `maps` file: an address range, permissions, offset, device, and
/// inode, each followed by one space, then the path, padded and possibly holding spaces.
/// Anonymous and pseudo mappings (`[stack]`) name no file.
struct Mapping<'l> {
    executable: bool,
    path: &'l [u8],
}

impl<'l> Mapping<'l> {
    fn parse(line: &'l [u8]) -> Option<Mapping<'l>> {
        let fields: Vec<&[u8]> = line.splitn(6, |&byte| byte == b' ').collect();
        let &[_, perms, _, _, inode, ref rest @ ..] = fields.as_slice() else {
            return None;
        };
        let [read, write, execute, shared] = *perms else {
            return None;
        };
        let known = matches!(read, b'r' | b'-')
            && matches!(write, b'w' | b'-')
            && matches!(execute, b'x' | b'-')
            && matches!(shared, b'p' | b's');
        if !known || inode.is_empty() {
            return None;
        }

        let path = rest.first().copied().unwrap_or_default();
        Some(Mapping {
            executable: execute == b'x',
            path: path.trim_ascii_start(),
        })
    }

    /// The paths of the file mapped, when it is a file mapped executable: as written,
    /// and with the kernel's `\012` read as a newline. The kernel does not escape a
    /// backslash, so a path holding a literal `\012` reads either way; both are kept.
    fn programs(&self) -> Vec<PathBuf> {
        if !self.executable || self.path.first() != Some(&b'/') {
            return Vec::new();
        }

        let raw = PathBuf::from(OsStr::from_bytes(self.path));
        let unescaped = PathBuf::from(OsStr::from_bytes(&unescape_newlines(self.path)));
        match raw == unescaped {
            true => vec![raw],
            false => vec![raw, unescaped],
        }
    }
}

/// The kernel writes a newline inside a mapped path as `\012`.
fn unescape_newlines(path: &[u8]) -> Vec<u8> {
    let mut unescaped = Vec::with_capacity(path.len());
    let mut at = 0;
    while at < path.len() {
        match path[at..].starts_with(b"\\012") {
            true => {
                unescaped.push(b'\n');
                at += 4;
            }
            false => {
                unescaped.push(path[at]);
                at += 1;
            }
        }
    }
    unescaped
}

fn unreadable_maps(pid: u32, line: &[u8]) -> String {
    format!(
        "cannot read {} line {:?}",
        maps_path(pid).display(),
        String::from_utf8_lossy(line)
    )
}

// parsing lsof

fn parse_pid(digits: &[u8]) -> Result<u32, String> {
    std::str::from_utf8(digits)
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| unreadable_lsof(digits))
}

fn unreadable_lsof(line: &[u8]) -> String {
    format!(
        "cannot read `{}` output line {:?}",
        running_argv(),
        String::from_utf8_lossy(line)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const LSOF: &str = "p650\nftxt\nn/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow\n\
                        p33012\nftxt\nn/opt/homebrew/Cellar/tmux/3.7c/bin/tmux\nftxt\nn/usr/lib/dyld\n";

    #[test]
    fn finds_a_program_inside_a_folder_whatever_name_launched_it() {
        let running = Running::parse_lsof(LSOF.as_bytes()).expect("lsof output parses");

        let found = running.inside(Path::new("/opt/homebrew/Cellar/tmux"));

        assert_eq!(
            found,
            Some(Program {
                pid: 33012,
                path: PathBuf::from("/opt/homebrew/Cellar/tmux/3.7c/bin/tmux"),
            })
        );
    }

    #[test]
    fn matches_whole_components_only() {
        let running = Running::parse_lsof(LSOF.as_bytes()).expect("lsof output parses");

        assert_eq!(running.inside(Path::new("/opt/homebrew/Cellar/tmu")), None);
        assert_eq!(
            running.inside(Path::new("/opt/homebrew/Cellar/tmux2")),
            None
        );
        assert!(running.inside(Path::new("/usr/lib/dyld")).is_some());
    }

    #[test]
    fn refuses_output_it_does_not_understand() {
        for text in ["p12\nx/what\n", "n/before/any/process\n", "pnot-a-pid\n"] {
            let parsed = Running::parse_lsof(text.as_bytes());

            assert!(parsed.is_err(), "{text:?}: {parsed:?}");
        }
    }

    const MAPS: &str = "55d0c-55d0d r--p 00000000 08:01 1312 /usr/bin/bash\n\
                        55d0d-55d0e r-xp 00001000 08:01 1312 /usr/bin/bash\n\
                        7f001-7f002 r-xp 00000000 08:01 2048     /opt/My App/bin/app (deleted)\n\
                        7f003-7f004 r--p 00000000 08:01 4096     /usr/lib/locale/C.utf8/LC_CTYPE\n\
                        7f005-7f006 rw-p 00000000 00:00 0 \n\
                        7ffd1-7ffd2 r-xp 00000000 00:00 0                          [vdso]\n";

    #[test]
    fn takes_every_file_a_process_maps_executable_from_proc_maps() {
        let running = Running::parse_maps([(4242, MAPS.as_bytes())]).expect("maps parse");

        let program = |path: &str| running.inside(Path::new(path)).map(|found| found.pid);
        assert_eq!(program("/usr/bin/bash"), Some(4242));
        assert_eq!(program("/opt/My App"), Some(4242));
        assert_eq!(program("/usr/lib/locale"), None);
    }

    #[test]
    fn reads_a_newline_the_kernel_escaped_in_a_mapped_path() {
        let maps = "1-2 r-xp 00000000 08:01 7 /opt/two\\012lines/bin/app\n";

        let running = Running::parse_maps([(9, maps.as_bytes())]).expect("maps parse");

        assert!(running.inside(Path::new("/opt/two\nlines")).is_some());
        assert!(running.inside(Path::new("/opt/two\\012lines")).is_some());
    }

    #[test]
    fn refuses_maps_it_does_not_understand() {
        for text in [
            "what\n",
            "55d0c-55d0d r-xp 00000000\n",
            "1-2 rx 0 0:0 1 /bin/sh\n",
            "1-2 r-Xp 0 0:0 1 /bin/sh\n",
        ] {
            let parsed = Running::parse_maps([(1, text.as_bytes())]);

            assert!(parsed.is_err(), "{text:?}: {parsed:?}");
        }
    }

    #[test]
    fn names_a_process_only_by_a_proc_entry_of_digits() {
        assert_eq!(pid_of(OsStr::new("4242")), Some(4242));
        for name in ["self", "+1", "", "12a"] {
            assert_eq!(pid_of(OsStr::new(name)), None, "{name:?}");
        }
    }
}
