# App and orphan cleanup

Status: implemented.

App modes are not available on Linux.

- On Linux, an app mode is refused as a usage error. *(agent-inferred)*

## `rosie clean app <X.app>`

Given an app bundle, rosie finds the files the app leaves behind (user preferences,
launch daemons, and similar), in the manner of AppCleaner.app and its family. The result
is a plan like any other ([plan.md](plan.md)).

| Item                               | Treatment                                              |
|------------------------------------|--------------------------------------------------------|
| the bundle itself                  | included, `clean`                                      |
| bundle-ID matches                  | `clean`                                                |
| name-only matches                  | aggressive (`skip`)                                    |
| launch agents and daemons          | `launchctl bootout` before the plist is deleted        |
| package receipts                   | `pkgutil --forget`                                     |
| login items, system extensions     | report-only, with manual steps                         |

- `Info.plist` is read with `plutil`.
- A bundle-ID match is a file or folder whose name equals the bundle ID or starts with
  `<id>.` (dot-bounded), plus the team-prefixed Group Containers form
  (`<team>.<id>`).
- A name-only match uses `CFBundleName`.
- A match claimed by an equal-or-longer installed bundle ID is `skip` (for example
  Chrome vs Chrome Canary).
- `--aggressive` does not make a claimed match `clean`.
- A claimed match, and a folder holding one, is `skip (another app's)`. *(agent-inferred)*
- `group.<id>` containers are not matched.
- An app whose bundle ID cannot be read is a report entry.
- `launchctl bootout` uses the domain `gui/<uid>` for a user LaunchAgent and `system`
  for `/Library/LaunchDaemons`, with the plist path. Bootout runs before that plist is
  deleted. A bootout of a job that is not loaded fails normally.
- `pkgutil --forget` is a tool command, outside the roots gate
  ([safety.md](safety.md#cleanup-targets)).
- An app argument with a symlink component is refused unless `enter_links` is `roots` or
  `all` ([safety.md](safety.md#symlinks)).
- Before listing leftovers, app mode runs the bundle's own delete checks. Any refusal
  (outside roots, mount point, running process, …) refuses the whole operation, naming
  the reason ([safety.md](safety.md#running-processes)).
- Every filesystem item is gated by `roots` ([safety.md](safety.md#roots)).

### App name matching

- The app argument is a wildcard pattern, as with `--only`
  ([cli.md](cli.md#patterns)): `rosie scan app Code` finds Visual Studio Code.
- rosie searches every applications folder for the pattern.
- The folders searched are `/Applications` and `~/Applications`, and one level of plain
  subfolders in them.
- `rosie scan app Foo.app` searches the applications folders for that app.
- A pattern ending in `.app` is compared against the app's full file name; any other
  pattern against the file name without its final `.app`. `Code.app` matches
  `Visual Studio Code.app` and `Xcode.app`, not `CodeWrangler.app`; `*code` matches
  `Xcode.app`.
- Several matches open the app picker, limited to the matches; with no terminal, they
  are a usage error whose hints give the command for each.
- An argument containing `/` is a path; its parts may hold wildcards, as in `tree <dir>`.
  *(agent-inferred)*
- A path with wildcards keeps only the `.app` folders it matches. *(agent-inferred)*
- A pattern that matches no app is an error: `no app matches <pattern>`.
  *(agent-inferred)*
- Its hint names the folders searched: the applications folders, or the folder a path
  pattern's wildcards are under. *(agent-inferred)*

## `rosie clean orphans`

Orphans mode finds leftovers of apps that are no longer installed. It is its own mode,
gated by `roots`, and every orphan item is aggressive.

- It searches the same locations as `clean app`.
- An app is installed when its bundle ID is found under `/Applications`,
  `~/Applications`, or `/System/Applications`. iOS and iPad apps are read from
  `Wrapper/<name>.app`. Installed checks fold case.
- An ID is an orphan only when nothing claims it. An ID is claimed by:
  - an installed app with that bundle ID;
  - an installed app sharing its vendor prefix (the first two dot-parts);
  - a currently loaded launchd job;
  - an installed Homebrew formula (`homebrew.mxcl.<formula>`).
- Loaded launchd jobs are those of the user domain (`launchctl list`) and of the system
  domain (`launchctl print system`, its `services` block).
- `launchctl list` output rosie cannot parse fails the orphans scan. *(agent-inferred)*
- Installed Homebrew formulae are the folder names in `/opt/homebrew/Cellar` and
  `/usr/local/Cellar`; `brew` is not run. A missing Cellar has no formulae, any other
  read error fails the scan, and a formula name that is not UTF-8 is ignored.
  *(agent-inferred)*
- A claimed ID claims a leftover whose name contains its dot-parts as whole consecutive
  parts, ignoring case. *(agent-inferred)*
- Claimed IDs never appear in orphans, `clean` or not.
- An app whose bundle ID cannot be read fails the orphans scan.
- An app without a bundle ID is a note in orphans.
- `com.apple.*` is excluded.
