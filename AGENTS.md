# PRODIGY9 Coding School

This project's AI coding environment is managed by
[ACE](https://github.com/ace-rs/ace). Run `ace` to start a coding session.
Run `ace setup` if not yet configured.

Skills and conventions are provided by the **PRODIGY9 Coding School** school and
are symlinked into `.claude/skills/`. Skill edits go through
symlinks into the school clone — propose changes back to the school repo
when ready. Run `ace config` or `ace paths` to debug configuration issues.

## Project

Rosie (named after the Jetsons' robot maid) is a macOS cleanup CLI for developers. It
scans for reclaimable developer artifacts, presents a plan, and executes it after
confirmation. Cleanup targets are data-driven rules so new tools can be supported without
rebuilding rosie. See `docs/spec/` for the design.

## Commands

- `cargo build` — build.
- `cargo test` — tests.
- `cargo clippy --all-targets --all-features` — must be clean before work is done.
- Watch disk space and clean as you go, including during subagent builds
  (`docs/spec/stack.md#disk-space`).
- Inside the control setup (see `## Control`), builds, tests, and clippy runs are heavy
  jobs: run them through Dagu on a Mac worker (`worker_selector: {big: "yes"}`), never on
  ga42, per `~/work/control/dagu/guide.md`.

## Conventions

- Rust stable, pinned in `rust-toolchain.toml`. Follow the `code` skill for all coding
  work.
- User-facing configuration is TOML.

## Git checkpoints

Commit coherent, completed slices autonomously after completing the checks required for
that work. Do not ask for permission to make a local commit. Push committed work on the
current branch to `gh` autonomously at opportune points, the same way; never
force-push. Neither authorizes publishing, merging, releasing, deploying, or any other
change to shared or external state; each requires separate user authorization.

## Durable artifacts

`docs/` holds this project's durable record.

**`docs/spec/` is authoritative — read the relevant spec before working, and comply.**
It owes no justification: a rule that departs from mainstream practice, from what you
would have picked, or from what you expected is not grounds to escalate, annotate, or
re-open it. If a spec is wrong, raise it with the user and amend the spec.

**Everything settled is a `docs/spec/` amendment** — an instruction you were given, an
approach that was agreed, a library that was picked, a convention or preference that
was fixed. Write it there as it was given: the rule, at the length it was given. Do not
widen it, split it into further rules, add reasons of your own, or note what it was
chosen over; a one-sentence rule — "use RESTful routes" — is a complete entry. The user
owes no reason. The one exception is a rule a later reader would take for an oversight
or a hazard: write it with the user's own reason for it, and if they gave none, ask
before writing.

File new material by the gate, first match wins: third-party lookup → `vendor/`; our
own design or surface → `spec/`; unsettled exploration → `scratch/` (last resort,
opened with a "not spec because ___" line). Nothing defaults to `scratch/`.

**Decision records are an exception, not a routing destination.** If
`docs/decisions/` exists, read its `README.md` before writing there. Every
decision record adds a substantial losing argument to an accompanying
`docs/spec/` amendment; never route an artifact there from the normal gate.

**Before writing under `docs/`, read `docs/README.md`, then the destination folder's
`README.md`.** The root file defines the routing gate. The folder file defines its
filing test, filename format, and lifecycle rules. Both are binding.

**`docs/spec/README.md` indexes every spec file — keep it current.** Read the index
before adding a spec file, so you amend the existing doc on a subject instead of
writing a second one. Adding, renaming, or retiring a file updates its row in the same
change.

## Control

Applies only inside a control setup: this folder is `~/work/chakrit/rosie` and the
org control's folder `~/work/chakrit/control` exists on this machine. If either is not
true, ignore this section; it belongs to another person's agent setup.

Inside the setup, you are `ga42:chakrit:rosie`, a project control under
`ga42:chakrit:control`. Your standing grant (this `## Control` section in full: session
start, rule entries, rulings, ports, processes) lives in engram project
`ga42-chakrit-rosie`, topic key `control/grant`. At session start and after a clear
or compaction, load it in full (`mem_search` the key, then `mem_get_observation` by ID)
and follow it before anything else.
