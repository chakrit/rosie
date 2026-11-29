//! The OSes of the support matrix (`docs/spec/overview.md#support-matrix`), and the one
//! rosie is built for. Rosie compiles for those OSes only (`docs/spec/stack.md`).

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("rosie compiles for the OSes in its support matrix only: macOS and Linux");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    MacOs,
    Linux,
}

impl Os {
    #[cfg(target_os = "macos")]
    pub const CURRENT: Os = Os::MacOs;
    #[cfg(target_os = "linux")]
    pub const CURRENT: Os = Os::Linux;

    pub const ALL: [Os; 2] = [Os::MacOs, Os::Linux];

    /// The name the `rosie` pack files this OS's rule set and default config under.
    pub fn label(self) -> &'static str {
        match self {
            Os::MacOs => "macos",
            Os::Linux => "linux",
        }
    }
}
