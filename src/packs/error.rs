use std::io;
use std::path::PathBuf;

use thiserror::Error;

use super::archive;
use super::source::Source;
use crate::os::Os;
use crate::{fs, name, rules};

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Fs(#[from] fs::Error),

    #[error("`{text}` is not a GitHub owner/repo whose names are valid pack names")]
    BadSource { text: String },

    #[error("`{text}` names a pack `user`, which is reserved for your own rules")]
    ReservedPack { text: String },

    #[error("cannot download {url}: {source}")]
    Download {
        url: String,
        #[source]
        source: io::Error,
    },

    #[error("the pack archive cannot be read: {0}")]
    Archive(#[source] io::Error),

    #[error("the pack archive entry {path} is refused: {refusal}", path = path.display(), refusal = refusal.label())]
    Unsafe { path: PathBuf, refusal: Refusal },

    #[error("the pack archive entry {path} is not inside the archive's single top folder", path = path.display())]
    OutsideTopFolder { path: PathBuf },

    #[error("the pack archive holds {path} twice", path = path.display())]
    Duplicate { path: PathBuf },

    #[error("the pack archive entry {path} is larger than {limit} bytes", path = path.display())]
    TooLarge { path: PathBuf, limit: u64 },

    #[error("the pack archive unpacks to more than {limit} bytes")]
    UnpackedTooLarge { limit: u64 },

    #[error("the pack archive has no rules/{}/*.toml files", Os::CURRENT.label())]
    NoRules,

    #[error("the pack archive has no {} at its root", archive::config_file_name())]
    NoConfig,

    #[error("the default {} is not UTF-8 text", archive::config_file_name())]
    ConfigNotText,

    #[error("the pack's rules are invalid: {0}")]
    InvalidRules(#[source] Box<rules::Error>),

    #[error(
        "{error}; putting the previous pack back also failed ({restore}); it is kept at {set_aside} and rosie tries again the next time it reads its packs",
        set_aside = set_aside.display(),
    )]
    Restore {
        #[source]
        error: Box<fs::Error>,
        restore: Box<Error>,
        set_aside: PathBuf,
    },

    #[error(
        "{error}; the previous pack is back in place, but clearing the copies beside it failed ({clear}); rosie tries again the next time it reads its packs"
    )]
    Leftover {
        #[source]
        error: Box<fs::Error>,
        clear: Box<Error>,
    },

    #[error("the pull time {path} is unreadable", path = path.display())]
    BadPullTime { path: PathBuf },

    #[error("the pack {pack} is already installed from {installed}")]
    PackNameTaken { pack: String, installed: Source },

    #[error("{path} is in the packs folder but is not a pack: its name is not UTF-8", path = path.display())]
    StrayNotUtf8 { path: PathBuf },

    #[error(
        "{path} is in the packs folder but is not a pack: its name is not a valid pack name: {source}",
        path = path.display(),
    )]
    StrayBadName { path: PathBuf, source: name::Error },

    #[error(
        "{path} is in the packs folder but is not a pack: the pack name `user` is reserved for your own rules",
        path = path.display(),
    )]
    StrayReserved { path: PathBuf },

    #[error(
        "{path} is in the packs folder but is not a pack: it is a {}, not a folder",
        kind.label(),
        path = path.display(),
    )]
    StrayNotAFolder { path: PathBuf, kind: fs::FileKind },

    #[error("no pack named {pack} is installed")]
    NotInstalled { pack: String },

    #[error("several installed packs are named {pack}: {sources}", sources = join(sources))]
    Ambiguous { pack: String, sources: Vec<Source> },
}

/// Why an archive entry is refused (`docs/spec/safety.md#rosies-own-data`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    Absolute,
    ParentDir,
    Symlink,
    Hardlink,
    Device,
    /// Fifos, sparse files, and every other entry type that is not a regular file or a
    /// folder.
    Special,
}

impl Refusal {
    pub fn label(self) -> &'static str {
        match self {
            Refusal::Absolute => "absolute path",
            Refusal::ParentDir => "`..` in its path",
            Refusal::Symlink => "symlink",
            Refusal::Hardlink => "hardlink",
            Refusal::Device => "device node",
            Refusal::Special => "not a regular file or folder",
        }
    }
}

fn join(sources: &[Source]) -> String {
    sources
        .iter()
        .map(Source::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}
