//! The version check of the system tools rosie runs
//! (`docs/spec/safety.md#system-tool-versions`): before a process first runs a tool, it
//! reads the tool's version, and a version rosie was not tested with draws a warning. The
//! run goes on either way.

use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use super::backend::{
    Argv, Backend, CommandOutput, DirEntry, Exit, Metadata, OwnVersion, SystemTool,
    VersionFormat, VersionSource,
};
use crate::os::Os;

/// The macOS version rosie was tested on; it stands for the tools that report no version
/// of their own.
pub const TESTED_MACOS: &str = "26.6.2";

/// A backend that checks each system tool's version once, before the first command that
/// runs it, and keeps the warnings until they are taken. Wrapping the one backend a
/// process uses makes the check once per process.
pub struct VersionCheck<B: Backend> {
    inner: B,
    state: Mutex<Checked>,
}

#[derive(Default)]
struct Checked {
    tools: Vec<&'static str>,
    macos: Option<Read>,
    warnings: Vec<UntestedVersion>,
}

/// A version rosie was not tested with, or one it could not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntestedVersion {
    Tool {
        tool: &'static str,
        found: String,
        tested: &'static str,
    },
    MacOs {
        tool: &'static str,
        found: String,
    },
    Unreadable {
        tool: &'static str,
        reason: String,
    },
}

/// The outcome of reading one version.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Found(String),
    Unreadable(String),
}

impl<B: Backend> VersionCheck<B> {
    pub fn new(inner: B) -> Self {
        VersionCheck {
            inner,
            state: Mutex::new(Checked::default()),
        }
    }

    /// The warnings gathered since the last call.
    pub fn take_warnings(&self) -> Vec<UntestedVersion> {
        std::mem::take(&mut self.lock().warnings)
    }

    /// Checks the tool `program` names, the first time a command runs it. A program that
    /// is no system tool, such as a tool rule's own shell, is not checked, nor is a tool
    /// rosie never runs on this OS.
    fn check(&self, program: &OsStr) {
        let Some(tool) = SystemTool::at_path(program) else {
            return;
        };
        let Some(source) = tool.version(self.inner.os()) else {
            return;
        };
        let mut state = self.lock();
        if state.tools.contains(&tool.path()) {
            return;
        }
        state.tools.push(tool.path());

        let warning = match source {
            VersionSource::Own(own) => self.own_warning(tool, own),
            VersionSource::MacOs => self.macos_warning(&mut state, tool),
            VersionSource::IsMacOs => None,
        };

        state.warnings.extend(warning);
    }

    fn own_warning(&self, tool: SystemTool, own: OwnVersion) -> Option<UntestedVersion> {
        let OwnVersion {
            args,
            format,
            tested,
        } = own;
        let argv = args.iter().fold(tool.argv(), |argv, arg| argv.arg(*arg));
        match self.read_version(&argv.into(), |text| format.read(text)) {
            Read::Found(found) if found == tested => None,
            Read::Found(found) => Some(UntestedVersion::Tool {
                tool: tool.path(),
                found,
                tested,
            }),
            Read::Unreadable(reason) => Some(UntestedVersion::Unreadable {
                tool: tool.path(),
                reason,
            }),
        }
    }

    /// The macOS version is read once and stands for every tool with no version of its
    /// own; each such tool draws its own warning.
    fn macos_warning(&self, state: &mut Checked, tool: SystemTool) -> Option<UntestedVersion> {
        let argv = SystemTool::SW_VERS.argv().arg("-productVersion");
        let macos = state
            .macos
            .get_or_insert_with(|| self.read_version(&argv.into(), read_macos));

        match macos {
            Read::Found(found) if found == TESTED_MACOS => None,
            Read::Found(found) => Some(UntestedVersion::MacOs {
                tool: tool.path(),
                found: found.clone(),
            }),
            Read::Unreadable(reason) => Some(UntestedVersion::Unreadable {
                tool: tool.path(),
                reason: format!("the macOS version: {reason}"),
            }),
        }
    }

    /// Runs a version probe and reads its stdout and stderr together, as the tools
    /// print their version to either.
    fn read_version(&self, argv: &Argv, read: impl Fn(&str) -> Option<&str>) -> Read {
        let output = match self.inner.run(argv) {
            Ok(output) => output,
            Err(error) => return Read::Unreadable(format!("{argv}: {error}")),
        };
        if !output.exit.success() {
            return Read::Unreadable(format!("{argv} failed"));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let text = format!("{stdout}{stderr}");
        match read(&text) {
            Some(found) => Read::Found(found.to_owned()),
            None => Read::Unreadable(format!("{argv} printed no version rosie can read")),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Checked> {
        self.state
            .lock()
            .expect("no thread panics while checking a version")
    }
}

/// `sw_vers -productVersion` prints the version alone, such as `26.6.2`.
fn read_macos(text: &str) -> Option<&str> {
    let version = text.trim();
    let well_formed = !version.is_empty()
        && version
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    well_formed.then_some(version)
}

impl fmt::Display for UntestedVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UntestedVersion::Tool {
                tool,
                found,
                tested,
            } => write!(
                f,
                "{tool} is version {found}; rosie was tested with {tested}"
            ),
            UntestedVersion::MacOs { tool, found } => write!(
                f,
                "{tool} comes with macOS {found}; rosie was tested on macOS {TESTED_MACOS}"
            ),
            UntestedVersion::Unreadable { tool, reason } => {
                write!(f, "cannot read the version of {tool}: {reason}")
            }
        }
    }
}

impl VersionFormat {
    /// The version in a tool's version output, if the output reads as this format.
    pub fn read(self, text: &str) -> Option<&str> {
        let found = match self {
            VersionFormat::Bash => after_in_first_line(text, "GNU bash, version ", '('),
            VersionFormat::Id => after_in_first_line(text, "id (GNU coreutils) ", '\n'),
            VersionFormat::Launchctl => {
                after_in_first_line(text, "Darwin Bootstrapper Version ", ':')
            }
            VersionFormat::Lsof => text
                .lines()
                .find_map(|line| line.trim_start().strip_prefix("revision:"))
                .map(str::trim),
            VersionFormat::Procps => after_in_first_line(text, "ps from procps-ng ", '\n'),
            VersionFormat::Sudo => after_in_first_line(text, "Sudo version ", '\n'),
        };
        found.filter(|version| !version.is_empty() && !version.contains(char::is_whitespace))
    }
}

/// What follows `prefix` at the start of the first line, up to `end` or the line's end.
fn after_in_first_line<'t>(text: &'t str, prefix: &str, end: char) -> Option<&'t str> {
    let first = text.lines().next()?;
    let rest = first.strip_prefix(prefix)?;
    let version = rest.split_once(end).map_or(rest, |(head, _)| head);
    Some(version.trim())
}

impl<B: Backend> Backend for VersionCheck<B> {
    fn os(&self) -> Os {
        self.inner.os()
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<DirEntry>> {
        self.inner.read_dir(path)
    }

    fn lstat(&self, path: &Path) -> io::Result<Metadata> {
        self.inner.lstat(path)
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }

    fn read_file(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.inner.read_file(path)
    }

    fn write_file(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.inner.write_file(path, contents)
    }

    fn create_file(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        self.inner.create_file(path, contents)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.inner.create_dir_all(path)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn remove_empty_dir(&self, path: &Path) -> io::Result<()> {
        self.inner.remove_empty_dir(path)
    }

    fn set_mode(&self, path: &Path, mode: u32) -> io::Result<()> {
        self.inner.set_mode(path, mode)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn run(&self, argv: &Argv) -> io::Result<CommandOutput> {
        self.check(argv.program());
        self.inner.run(argv)
    }

    fn run_streaming<F: FnMut(&str)>(&self, argv: &Argv, on_line: F) -> io::Result<Exit> {
        self.check(argv.program());
        self.inner.run_streaming(argv, on_line)
    }

    fn sudo(&self, argv: &Argv, stdin: &[u8]) -> io::Result<CommandOutput> {
        self.check(OsStr::new(SystemTool::SUDO.path()));
        self.inner.sudo(argv, stdin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::fake::{Call, FakeBackend};

    fn printed(text: &str) -> CommandOutput {
        CommandOutput {
            exit: Exit::Code(0),
            stdout: text.as_bytes().to_vec(),
            stderr: Vec::new(),
        }
    }

    fn probe(tool: SystemTool, args: &[&str]) -> Argv {
        args.iter()
            .fold(Argv::new(tool.path()), |argv, arg| argv.arg(*arg))
    }

    fn runs_of(fake: &FakeBackend, argv: &Argv) -> usize {
        fake.calls()
            .into_iter()
            .filter(|call| *call == Call::Run(argv.clone()))
            .count()
    }

    /// Runs a tool's own command through the check, ignoring what the fake answers.
    fn use_tool(check: &VersionCheck<&FakeBackend>, tool: SystemTool) {
        let ran = check.run(&Argv::new(tool.path()).arg("whatever"));
        drop(ran);
    }

    #[test]
    fn reads_each_tools_own_version_output() {
        let cases = [
            (
                VersionFormat::Lsof,
                "lsof version information:\n    revision: 4.91\n    latest revision: ftp://x\n",
                Some("4.91"),
            ),
            (
                VersionFormat::Launchctl,
                "Darwin Bootstrapper Version 7.0.0: Fri Jul 31 21:16:41 PDT 2026; root:libxpc\n",
                Some("7.0.0"),
            ),
            (
                VersionFormat::Sudo,
                "Sudo version 1.9.17p2\nSudoers policy plugin version 1.9.17p2\n",
                Some("1.9.17p2"),
            ),
            (
                VersionFormat::Bash,
                "GNU bash, version 3.2.57(1)-release (arm64-apple-darwin25)\nCopyright\n",
                Some("3.2.57"),
            ),
            (
                VersionFormat::Lsof,
                "usage: lsof [-?abhKlnNoOPRtUvVX]\n",
                None,
            ),
            (
                VersionFormat::Procps,
                "ps from procps-ng 4.0.4\n",
                Some("4.0.4"),
            ),
            (
                VersionFormat::Id,
                "id (GNU coreutils) 9.7\nCopyright (C) 2025 Free Software Foundation, Inc.\n",
                Some("9.7"),
            ),
            (VersionFormat::Sudo, "", None),
            (VersionFormat::Procps, "ps: unknown option -V\n", None),
            (
                VersionFormat::Bash,
                "zsh 5.9 (arm64-apple-darwin25)\n",
                None,
            ),
        ];

        for (format, text, expected) in cases {
            assert_eq!(format.read(text), expected, "{format:?} reading {text:?}");
        }
    }

    #[test]
    fn a_tested_version_draws_no_warning() {
        let fake = FakeBackend::new();
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::LSOF);

        assert_eq!(check.take_warnings(), Vec::new());
        assert_eq!(runs_of(&fake, &probe(SystemTool::LSOF, &["-v"])), 1);
    }

    #[test]
    fn an_untested_version_warns_once_however_often_the_tool_runs() {
        let fake = FakeBackend::new();
        fake.respond(
            probe(SystemTool::LSOF, &["-v"]),
            printed("lsof version information:\n    revision: 4.99\n"),
        );
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::LSOF);
        use_tool(&check, SystemTool::LSOF);

        let expected = UntestedVersion::Tool {
            tool: "/usr/sbin/lsof",
            found: "4.99".to_owned(),
            tested: "4.91",
        };
        assert_eq!(check.take_warnings(), vec![expected]);
        assert_eq!(runs_of(&fake, &probe(SystemTool::LSOF, &["-v"])), 1);
    }

    #[test]
    fn tools_without_a_version_warn_by_the_macos_version_read_once() {
        let fake = FakeBackend::new();
        let sw_vers = probe(SystemTool::SW_VERS, &["-productVersion"]);
        fake.respond(sw_vers.clone(), printed("27.0\n"));
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::PS);
        use_tool(&check, SystemTool::PLUTIL);
        use_tool(&check, SystemTool::PS);

        let warned_for = |tool: &'static str| UntestedVersion::MacOs {
            tool,
            found: "27.0".to_owned(),
        };
        assert_eq!(
            check.take_warnings(),
            vec![warned_for("/bin/ps"), warned_for("/usr/bin/plutil")]
        );
        assert_eq!(runs_of(&fake, &sw_vers), 1);
    }

    #[test]
    fn only_the_tools_a_process_runs_are_checked() {
        let fake = FakeBackend::new();
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::LSOF);

        let probed_sudo = runs_of(&fake, &probe(SystemTool::SUDO, &["-V"]));
        let probed_macos = runs_of(&fake, &probe(SystemTool::SW_VERS, &["-productVersion"]));
        assert_eq!((probed_sudo, probed_macos), (0, 0));
    }

    #[test]
    fn a_tool_rules_own_shell_is_not_checked() {
        let fake = FakeBackend::new();
        let check = VersionCheck::new(&fake);

        let ran = check.run(&Argv::new("/opt/homebrew/bin/fish").arg("-c").arg("true"));
        drop(ran);

        let probes = fake
            .calls()
            .into_iter()
            .filter(
                |call| matches!(call, Call::Run(argv) if argv.program() != "/opt/homebrew/bin/fish"),
            )
            .count();
        assert_eq!(probes, 0);
    }

    #[test]
    fn sudo_checks_sudo_and_an_unreadable_version_warns() {
        let fake = FakeBackend::new();
        fake.respond(
            probe(SystemTool::SUDO, &["-V"]),
            printed("usage: sudo -h\n"),
        );
        let check = VersionCheck::new(&fake);

        let ran = check.sudo(&Argv::new("/x/rosie"), b"");
        drop(ran);

        let warnings = check.take_warnings();
        assert!(
            matches!(
                warnings.as_slice(),
                [UntestedVersion::Unreadable {
                    tool: "/usr/bin/sudo",
                    ..
                }]
            ),
            "{warnings:?}"
        );
    }

    /// `docs/spec/safety.md#system-tool-versions`: on Linux every tool reports its own
    /// version, and no macOS version is read.
    #[test]
    fn on_linux_tools_report_their_own_versions() {
        let fake = FakeBackend::new();
        fake.run_on_linux();
        fake.respond(probe(SystemTool::PS, &["-V"]), printed("ps from procps-ng 4.1.0\n"));
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::PS);
        use_tool(&check, SystemTool::ID);
        use_tool(&check, SystemTool::BASH);

        let expected = UntestedVersion::Tool {
            tool: "/bin/ps",
            found: "4.1.0".to_owned(),
            tested: "4.0.4",
        };
        assert_eq!(check.take_warnings(), vec![expected]);
        let sw_vers = probe(SystemTool::SW_VERS, &["-productVersion"]);
        assert_eq!(runs_of(&fake, &sw_vers), 0);
    }

    #[test]
    fn on_linux_a_macos_only_tool_is_not_checked() {
        let fake = FakeBackend::new();
        fake.run_on_linux();
        let check = VersionCheck::new(&fake);

        use_tool(&check, SystemTool::LAUNCHCTL);

        assert_eq!(check.take_warnings(), Vec::new());
        assert_eq!(runs_of(&fake, &probe(SystemTool::LAUNCHCTL, &["version"])), 0);
    }
}
