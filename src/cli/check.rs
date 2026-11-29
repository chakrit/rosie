//! `rosie check <path>…`: one line per path saying what a plan would do with it
//! (`docs/spec/cli.md#check`).
//!
//! Each path is scanned by [`crate::scan::Scanner::path`], which walks toward it and
//! through it as a `tree` walk does, so its verdict is the plan's. A path that would be
//! an entry, or lies inside one, takes the plan's status word; any other takes a scan
//! report word: `in use`, `skipped`, or `no rule`.
//!
//! On macOS, an `.app` bundle the walk claims nothing at or above, and skips only as a
//! closed bundle, is judged instead from the plan [`apps::scan_app`] makes for it, as `rosie
//! scan app` would plan it; a process running from it makes it `in use`, any other
//! refusal of the bundle, or a bundle that cannot be read, makes it `skipped` with the
//! error's text, and any other error of that scan fails `check` as it fails `scan`.

use std::path::{Path, PathBuf};

use super::args::{CheckArgs, enter_hint};
use super::console::{Console, Finish};
use super::entry_text::{sides, status_hints, sudo_note};
use super::findings::problem_line;
use super::session::Session;
use super::shown::Shown;
use super::{Error, ExitStatus};
use crate::apps::{self, AppScanner};
use crate::fs::{self, Backend, EnterLinks, FsOp, UserInput};
use crate::hint::{Command, Hint, hints_text};
use crate::os::Os;
use crate::output::Palette;
use crate::packs::Network;
use crate::plan::{Counted, Delete, PlanStats, SkipReason, StatusKind};
use crate::scan::{
    self, Needs, PathScan, PathVerdict, Place, Planned, Refused, Settings, Skipped, WalkSkip,
};

impl<'a, B: Backend + Sync, N: Network, C: Console> Session<'a, B, N, C> {
    /// Prints one line per path, in columns, after scanning them all with one context,
    /// so one running-process snapshot, and one read of the installed apps, serves every
    /// path. Exits 0 when any path would be
    /// cleaned, else 1.
    pub fn check(&mut self, args: CheckArgs) -> Result<ExitStatus, Error> {
        let config = self.config()?;
        // The settings `rosie scan app` runs with under the same flags.
        let app_mode = args.flags.settings(config.walk);
        let scanner = self.rule_scanner(&config, app_mode, &args.rules)?;
        // App modes are not available on Linux (`docs/spec/app.md`), so a bundle keeps
        // the walk's verdict there.
        let app_scanner = match self.os() {
            Os::MacOs => Some(AppScanner::new(scanner.ctx())),
            Os::Linux => None,
        };

        let mut lines = Vec::new();
        for typed in &args.paths {
            let typed = self.absolute(typed);
            let progress = self.console.progress();
            let scanned = scanner.path(&typed, &progress);
            progress.finish()?;
            let line = match scanned {
                Ok(scanned) => self.judged(&scanned, app_scanner.as_ref(), app_mode)?,
                Err(scan::Error::Missing { path }) => Line {
                    word: Word::NoRule,
                    path: self.tilde().path(&path),
                    reason: "does not exist".to_owned(),
                },
                Err(scan::Error::PathRefused(error)) => Line {
                    word: Word::Skipped,
                    path: self.tilde().path(&typed),
                    reason: self.refusal_reason(&error),
                },
                Err(error) => return Err(error.into()),
            };
            lines.push(line);
        }

        let cleaned = lines
            .iter()
            .any(|line| matches!(line.word, Word::Plan(StatusKind::Clean)));
        for text in in_rows(&lines) {
            self.say(&text)?;
        }
        Ok(ExitStatus::failed_if(!cleaned))
    }

    /// The line for a scanned path, from app mode when the walk leaves the path to it and
    /// app modes are available; the scan's problems go to stderr as `scan` prints them.
    fn judged(
        &mut self,
        scanned: &PathScan,
        app_scanner: Option<&AppScanner<&'a B>>,
        app_mode: Settings,
    ) -> Result<Line, Error> {
        for problem in &scanned.scan.problems {
            let line = problem_line(problem);
            self.note(line.mark, &line.text)?;
        }
        let path = &scanned.path;
        let verdict = scanned.scan.verdict(path);
        let shown = self.tilde();
        match app_scanner {
            Some(apps) if leaves_to_app_mode(&verdict, path) => {
                self.app_line(apps, path, app_mode, &verdict)
            }
            _ => Ok(line(&verdict, path, &shown)),
        }
    }

    /// The line for the `.app` at `path` from the plan `rosie scan app` makes for it:
    /// `in use` when that scan refuses the bundle for a process running from it, and
    /// `skipped` with the error's text when it refuses or cannot read the bundle for any
    /// other reason, plus the hints that let it in when it is outside the roots. The walk's
    /// `verdict` decides when the path is not an app after all; any other error of that
    /// scan is not about the bundle and propagates.
    fn app_line(
        &self,
        app_scanner: &AppScanner<&'a B>,
        path: &Path,
        app_mode: Settings,
        verdict: &PathVerdict,
    ) -> Result<Line, Error> {
        let shown = self.tilde();

        let scanned = self.with_progress(|progress| app_scanner.scan(path, &app_mode, progress))?;
        let allow = match &scanned {
            Err(apps::Error::Refused {
                source: fs::Error::OutsideRoots { path: refused },
                ..
            }) => Some(hints_text(&Hint::allow_in_roots(Path::new(
                &shown.path(refused),
            )))),
            _ => None,
        };

        let (word, reason) = match scanned {
            Ok(scan) => return Ok(line(&scan.verdict(path), path, &shown)),
            Err(apps::Error::NotAnApp { .. }) => return Ok(line(verdict, path, &shown)),
            Err(apps::Error::Refused {
                source: fs::Error::Running { pid, program, .. },
                ..
            }) => (Word::InUse, running(&program, pid)),
            Err(
                error @ (apps::Error::Refused { .. }
                | apps::Error::UnreadableBundle { .. }
                | apps::Error::NoInfoPlist { .. }
                | apps::Error::MissingKey { .. }
                | apps::Error::InvalidBundleId { .. }
                | apps::Error::Placeholder { .. }
                | apps::Error::Mount { .. }),
            ) => {
                let parts: Vec<String> = [Some(error.to_string()), allow]
                    .into_iter()
                    .flatten()
                    .collect();
                (Word::Skipped, parts.join("; "))
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Line {
            word,
            path: shown.path(path),
            reason,
        })
    }

    /// Why a typed path was refused. A path through a symlink names the link and where
    /// it leads, and the `enter_links` level that allows it; any other refusal is the
    /// filesystem's own words.
    fn refusal_reason(&self, error: &fs::Error) -> String {
        match error {
            fs::Error::Symlink { link, .. } => self.symlink_reason(error, link),
            fs::Error::Io { .. }
            | fs::Error::Command { .. }
            | fs::Error::ToolFailed { .. }
            | fs::Error::ToolNotUtf8 { .. }
            | fs::Error::NotAnEntryName { .. }
            | fs::Error::Relative { .. }
            | fs::Error::OutsideRoots { .. }
            | fs::Error::Misspelled { .. }
            | fs::Error::CrossesVolume { .. }
            | fs::Error::Placeholder { .. }
            | fs::Error::LinkDangling { .. }
            | fs::Error::LinkLoop { .. }
            | fs::Error::Running { .. }
            | fs::Error::RunningUnknown { .. }
            | fs::Error::NotAFolder { .. }
            | fs::Error::Glob(_)
            | fs::Error::PatternNotUtf8 { .. }
            | fs::Error::OutsideOwnData { .. }
            | fs::Error::OwnFolderItself { .. } => error.to_string(),
        }
    }

    /// `error` refusing `link`: where the link leads, and the `enter_links` level that
    /// allows it.
    fn symlink_reason(&self, error: &fs::Error, link: &Path) -> String {
        let shown = self.tilde();
        let allow = Hint::run("to allow it", [Command::ConfigSetLinks(EnterLinks::Roots)]);
        match UserInput::path(link, EnterLinks::Roots).perform(&self.own) {
            Ok(target) => format!(
                "through symlink {} → {}; {}",
                shown.path(link),
                shown.path(&target),
                allow.compact(Palette::plain())
            ),
            Err(unfollowed) => format!("{error}; {unfollowed}"),
        }
    }
}

/// One path's verdict: status, path, and the reason with any hint.
struct Line {
    word: Word,
    path: String,
    reason: String,
}

/// A line's status: a plan word for a would-be entry, a scan report word otherwise.
#[derive(Clone, Copy)]
enum Word {
    Plan(StatusKind),
    InUse,
    Skipped,
    NoRule,
}

impl Word {
    fn label(self) -> &'static str {
        match self {
            Word::Plan(kind) => kind.label(),
            Word::InUse => "in use",
            Word::Skipped => "skipped",
            Word::NoRule => "no rule",
        }
    }
}

/// Each line's status and path, the path last, then its reason with any hint on the
/// lines below, under the path.
fn in_rows(lines: &[Line]) -> Vec<String> {
    let width = lines
        .iter()
        .map(|line| line.word.label().chars().count())
        .max()
        .unwrap_or(0);
    let under_path = " ".repeat(width + 2);

    lines
        .iter()
        .map(|line| {
            let reason: String = line
                .reason
                .lines()
                .map(|text| format!("\n{under_path}{text}"))
                .collect();
            format!("{:<width$}  {}{reason}", line.word.label(), line.path)
        })
        .collect()
}

/// Whether the walk leaves `path` to app mode: it is named as an `.app`, nothing at or
/// above it is a plan entry, in use, or unread, and the walk skipped nothing above it,
/// nor it for any reason but that it is a closed bundle.
fn leaves_to_app_mode(verdict: &PathVerdict, path: &Path) -> bool {
    let unclaimed = match verdict {
        PathVerdict::Entry { .. } | PathVerdict::InUse { .. } | PathVerdict::Unread(_) => false,
        PathVerdict::Skipped(skipped) => {
            skipped.met_at == path && skipped.reason == WalkSkip::Closed(Needs::BUNDLES)
        }
        PathVerdict::Holds(_) | PathVerdict::HoldsUnplanned { .. } | PathVerdict::NoRule => true,
    };
    unclaimed && apps::is_app_path(path)
}

/// The line for `path`, the real path `verdict` is about.
fn line(verdict: &PathVerdict, path: &Path, shown: &Shown) -> Line {
    let (word, reason) = match verdict {
        PathVerdict::Entry {
            delete,
            planned,
            place,
        } => (
            Word::Plan(delete.status.kind()),
            entry_reason(delete, planned, *place, shown),
        ),
        PathVerdict::InUse { refused, place } => {
            (Word::InUse, in_use_reason(refused, *place, shown))
        }
        PathVerdict::Skipped(skipped) => (Word::Skipped, skip_reason(skipped)),
        PathVerdict::Unread(problem) => (Word::Skipped, problem.to_string()),
        PathVerdict::Holds(stats) => holds(stats, path, shown),
        PathVerdict::HoldsUnplanned { in_use, skipped } => {
            holds_unplanned(*in_use, *skipped, path, shown)
        }
        PathVerdict::NoRule => (
            Word::NoRule,
            "no rule matches it or anything inside".to_owned(),
        ),
    };
    Line {
        word,
        path: shown.path(path),
        reason,
    }
}

/// `rosie/node-modules (normal)` at the entry, `inside <entry> (<rules>)` below it,
/// `needs sudo` when it is not the user's, then the hints that would change its status.
fn entry_reason(delete: &Delete, planned: &Planned, place: Place, shown: &Shown) -> String {
    let rules = delete.rules.join(", ");
    let what = match (place, planned) {
        (Place::Inside, _) => Some(format!("inside {} ({rules})", shown.path(&delete.path))),
        (Place::At, Planned::Clean(tier)) => Some(format!("{rules} ({})", tier.label())),
        (Place::At, Planned::Skip(reason @ SkipReason::OutsideRoots)) => {
            reason.label().map(str::to_owned)
        }
        (Place::At, Planned::Skip(reason)) => match reason.label() {
            Some(words) => Some(format!("{rules} ({words})")),
            None => Some(rules),
        },
        (Place::At, Planned::Conflict(disagreement)) => Some(sides(disagreement)),
    };
    let sudo = sudo_note(delete.run_as);
    let hints = status_hints(&delete.status, &PathBuf::from(shown.path(&delete.path)));
    let hints = (!hints.is_empty()).then(|| hints_text(&hints));

    let parts: Vec<String> = [what, sudo, hints].into_iter().flatten().collect();
    parts.join("; ")
}

/// `running: Slack (pid 4123)`, after `inside <item> (<rules>)` below the item.
fn in_use_reason(refused: &Refused, place: Place, shown: &Shown) -> String {
    let running = running(&refused.program, refused.pid);
    match place {
        Place::At => running,
        Place::Inside => format!(
            "inside {} ({}); {running}",
            shown.path(&refused.path),
            refused.rules.join(", ")
        ),
    }
}

/// `running: Slack (pid 4123)`, naming the program by its file name.
fn running(program: &Path, pid: u32) -> String {
    let name = program.file_name().unwrap_or(program.as_os_str());
    format!("running: {} (pid {pid})", name.to_string_lossy())
}

/// The skip's reason, then the flags that would enter it.
fn skip_reason(skipped: &Skipped) -> String {
    let reason = skipped.reason.reason();
    let hint = match skipped.reason {
        WalkSkip::Closed(needs) => Some(enter_hint(needs).compact(Palette::plain())),
        WalkSkip::LinkOutsideRoots
        | WalkSkip::SealedMount
        | WalkSkip::SealedPlaceholder
        | WalkSkip::Denied
        | WalkSkip::LinkWalked
        | WalkSkip::LinkLoop
        | WalkSkip::LinkDangling => None,
    };
    match hint {
        Some(enter) => format!("{reason}; {enter}"),
        None => reason,
    }
}

/// The most consequential status among the entries inside `path`, and `contains 3
/// items: 2 clean, 1.4 GB; 1 skip (aggressive), 210 MB; see rosie scan tree <path>`.
fn holds(stats: &PlanStats, path: &Path, shown: &Shown) -> (Word, String) {
    let [clean, skips @ .., conflicts] = stats.counted();
    let present: Vec<Counted> = std::iter::once(conflicts)
        .chain(std::iter::once(clean))
        .chain(skips)
        .filter(|counted| !counted.tally.is_empty())
        .collect();
    let kind = present
        .first()
        .expect("a folder holding plan entries holds at least one status")
        .kind;

    let items: usize = present.iter().map(|counted| counted.tally.items).sum();
    let noun = match items {
        1 => "item",
        _ => "items",
    };
    let counts: Vec<String> = present
        .iter()
        .map(|counted| {
            let tally = counted.tally;
            format!("{} {}, {}", tally.items, counted.label, tally.size)
        })
        .collect();
    let reason = format!(
        "contains {items} {noun}: {}; see {}",
        counts.join("; "),
        Command::ScanTree(PathBuf::from(shown.path(path)))
    );
    (Word::Plan(kind), reason)
}

/// `in use` when anything inside runs, else `skipped`, with `contains 1 in use, 2
/// skipped; see rosie scan tree <path>`.
fn holds_unplanned(in_use: usize, skipped: usize, path: &Path, shown: &Shown) -> (Word, String) {
    let word = match in_use {
        0 => Word::Skipped,
        _ => Word::InUse,
    };
    let counts = [(in_use, Word::InUse), (skipped, Word::Skipped)];
    let parts: Vec<String> = counts
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, counted)| format!("{count} {}", counted.label()))
        .collect();
    let reason = format!(
        "contains {}; see {}",
        parts.join(", "),
        Command::ScanTree(PathBuf::from(shown.path(path)))
    );
    (word, reason)
}
