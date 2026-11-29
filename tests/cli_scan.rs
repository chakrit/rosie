//! Sandbox tier: scanning, running, the skip lines, first-run pulls, and exit codes.

mod cli_fixture;
mod pack_fixture;
mod tarball;

use std::io::ErrorKind;

use cli_fixture::{CARGO_RULE, CONFIG_FILE, CWD, HOME, NOW, ROSIE_URL, Sandbox, Script, at};
use pack_fixture::Canned;
use rosie::cli::ExitStatus;
use rosie::fs::{CommandOutput, Exit, Op, SystemTool};
use rosie::packs::MONTH;
use tarball::{CONFIG, RULES, TOP, Tarball};

/// How the plan listing starts for one node project at `~/src/app`
/// (`docs/spec/plan.md#plan-listing`).
const LISTED_APP: &str = "~/src/app\n  4.1 KB  rosie/node-modules  node_modules\n";

// walk skips name the path and why

#[test]
fn each_walk_skip_names_its_path_and_reason() {
    let sandbox = Sandbox::new();
    sandbox.fake.add_dir(format!("{CWD}/Foo.app"));
    sandbox.fake.add_dir(format!("{CWD}/vol"));
    sandbox.fake.mount(format!("{CWD}/vol"), 2);
    sandbox.fake.add_dir(format!("{CWD}/cloud"));
    sandbox.fake.make_dataless(format!("{CWD}/cloud"));
    sandbox.fake.add_dir(format!("{CWD}/locked"));
    sandbox.fake.fail_on(
        format!("{CWD}/locked"),
        Op::ReadDir,
        ErrorKind::PermissionDenied,
    );

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);
    let listed = sandbox.run(&["scan", "tree", "."]);

    ran.assert_status(ExitStatus::Success);
    for line in [
        format!("- skipped {CWD}/Foo.app: bundle (to enter it: --enter-bundles)"),
        format!("- skipped {CWD}/vol: another volume (to cross it: --enter-mounts)"),
        format!(
            "- skipped {CWD}/cloud: cloud placeholder, not downloaded (to open it: --enter-placeholders)"
        ),
        format!("- skipped {CWD}/locked: permission denied"),
    ] {
        assert!(
            ran.stderr.lines().any(|shown| shown == line),
            "{line}\n{}",
            ran.stderr
        );
    }
    assert!(
        ran.stderr
            .contains("walk skipped 1 bundle, 1 mount, 1 placeholder, 1 denied"),
        "{}",
        ran.stderr
    );
    // On a terminal the skips sit in the listing (`docs/spec/plan.md#plan-listing`).
    assert!(
        listed
            .stdout
            .contains("skipped: bundle; to enter it: --enter-bundles"),
        "{}",
        listed.stdout
    );
    assert!(!listed.stderr.contains("- skipped "), "{}", listed.stderr);
}

/// A folder closed several ways at once names every closure and every flag it needs.
#[test]
fn a_skip_closed_several_ways_names_every_flag_it_needs() {
    let sandbox = Sandbox::new();
    sandbox.fake.add_dir(format!("{CWD}/Old.app"));
    sandbox.fake.mount(format!("{CWD}/Old.app"), 2);
    sandbox.fake.make_dataless(format!("{CWD}/Old.app"));

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);

    ran.assert_status(ExitStatus::Success);
    let line = format!(
        "- skipped {CWD}/Old.app: cloud placeholder, not downloaded; bundle; another volume \
         (to enter it: --enter-placeholders --enter-bundles --enter-mounts)"
    );
    assert!(
        ran.stderr.lines().any(|shown| shown == line),
        "{line}\n{}",
        ran.stderr
    );
    assert!(
        ran.stderr.contains("walk skipped 1 placeholder"),
        "{}",
        ran.stderr
    );
}

/// A matched mount root is never planned, whatever the flags, so its skip line names no
/// flag to try, even with `--enter-mounts` already given.
#[test]
fn a_matched_mount_root_names_no_flag_to_try() {
    let sandbox = Sandbox::new();
    let node_modules = format!("{CWD}/app/node_modules");
    sandbox.node_project(&format!("{CWD}/app"));
    sandbox.fake.mount(&node_modules, 2);

    let ran = sandbox.run(&["scan", "tree", ".", "--toml", "--enter-mounts"]);

    ran.assert_status(ExitStatus::Success);
    let line = format!("- skipped {node_modules}: mount point, never entered or a target");
    assert!(
        ran.stderr.lines().any(|shown| shown == line),
        "{line}\n{}",
        ran.stderr
    );
    assert!(!ran.stdout.contains(&node_modules), "{}", ran.stdout);
}

/// `--enter-links=all` follows a link into the roots; a link out of them is a skip that
/// names the folder and the `roots add` that would let it in
/// (`docs/spec/safety.md#enter_links`).
#[test]
fn enter_links_all_follows_links_and_suggests_roots_add_for_one_outside() {
    let sandbox = Sandbox::with_roots(&[CWD]);
    sandbox.node_project("/Users/me/elsewhere/app");
    sandbox
        .fake
        .add_symlink(format!("{CWD}/linked"), "/Users/me/elsewhere");
    sandbox.node_project(&format!("{CWD}/mine"));
    sandbox
        .fake
        .add_symlink(format!("{CWD}/alias"), format!("{CWD}/mine"));

    let without = sandbox.run(&["scan", "tree", ".", "--toml"]);
    let with = sandbox.run(&["scan", "tree", ".", "--toml", "--enter-links=all"]);
    let invalid = sandbox.run(&["scan", "tree", ".", "--enter-links=yes"]);

    let line = "- skipped /Users/me/elsewhere: linked to from the roots, but outside them\n  \
                to allow just it:\n    \
                rosie roots add /Users/me/elsewhere\n  \
                or to allow its folder:\n    \
                rosie roots add /Users/me\n";
    assert!(!without.stderr.contains(line), "{}", without.stderr);
    assert!(with.stderr.contains(line), "{line}\n{}", with.stderr);
    assert!(with.stdout.contains(&format!("{CWD}/mine/node_modules")));
    assert!(!with.stdout.contains("/Users/me/elsewhere/app/node_modules"));
    invalid.assert_status(ExitStatus::Usage);
}

#[test]
fn each_walk_flag_enters_what_it_names() {
    let cases = [
        ("--enter-bundles", "Foo.app"),
        ("--enter-mounts", "vol"),
        ("--enter-placeholders", "cloud"),
    ];
    for (flag, folder) in cases {
        let sandbox = Sandbox::new();
        let dir = format!("{CWD}/{folder}");
        sandbox.node_project(&format!("{dir}/app"));
        match folder {
            "vol" => sandbox.fake.mount(&dir, 2),
            "cloud" => sandbox.fake.make_dataless(&dir),
            _ => {}
        }
        let target = format!("{dir}/app/node_modules");

        let without = sandbox.run(&["scan", "tree", ".", "--toml"]);
        let with = sandbox.run(&["scan", "tree", ".", "--toml", flag]);

        assert!(
            !without.stdout.contains(&target),
            "{flag}: {}",
            without.stdout
        );
        assert!(with.stdout.contains(&target), "{flag}: {}", with.stdout);
    }
}

#[test]
fn a_target_a_process_runs_from_is_skipped_naming_the_process() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));
    sandbox
        .fake
        .respond_running(&[(77, &format!("{CWD}/app/node_modules/.bin/vite"))]);

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);

    ran.assert_status(ExitStatus::Success);
    let line = format!(
        "- skipped {CWD}/app/node_modules (4.1 KB): in use by process 77 ({CWD}/app/node_modules/.bin/vite)"
    );
    assert!(
        ran.stderr.lines().any(|shown| shown == line),
        "{}",
        ran.stderr
    );
    assert!(!ran.stdout.contains("[[delete]]"), "{}", ran.stdout);
}

#[test]
fn clean_counts_a_target_a_process_runs_from_in_the_end_of_run_skips_with_its_size() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));
    sandbox.node_project(&format!("{CWD}/lib"));
    sandbox
        .fake
        .respond_running(&[(77, &format!("{CWD}/app/node_modules/.bin/vite"))]);

    let ran = sandbox.run_with(Script::terminal().answer("y"), &["clean", "tree", "."]);

    ran.assert_status(ExitStatus::Success);
    assert!(sandbox.exists(&format!("{CWD}/app/node_modules/left-pad/index.js")));
    assert!(!sandbox.exists(&format!("{CWD}/lib/node_modules")));
    assert!(
        ran.stderr
            .lines()
            .any(|shown| shown == "  skipped: 1 item, 4.1 KB (running process 1 item, 4.1 KB)"),
        "{}",
        ran.stderr
    );
}

// run skips name the path and why

fn delete_entry(path: &str, sudo: bool) -> String {
    let sudo = match sudo {
        true => "sudo = true\n",
        false => "",
    };
    format!(
        "\n[[delete]]\npath = \"{path}\"\ntype = \"folder\"\nsize = 4096\nrules = [\"rosie/x\"]\nstatus = \"clean\"\n{sudo}"
    )
}

fn plan(entries: &[String]) -> String {
    format!("version = 1\n{}", entries.concat())
}

#[test]
fn a_stale_entry_is_skipped_naming_why() {
    let sandbox = Sandbox::new();
    let gone = format!("{CWD}/gone");

    let ran = sandbox.run_with(
        Script::piped().stdin(&plan(&[delete_entry(&gone, false)])),
        &["run", "-"],
    );

    ran.assert_status(ExitStatus::Success);
    let line = format!("- skipped (stale) {gone} (4.1 KB): no longer exists");
    assert!(
        ran.stderr.lines().any(|shown| shown == line),
        "{}",
        ran.stderr
    );
}

#[test]
fn an_entry_a_process_runs_from_is_skipped_at_run_naming_the_process() {
    let sandbox = Sandbox::new();
    let busy = format!("{CWD}/busy");
    sandbox.fake.add_file(format!("{busy}/bin/tool"), "x");
    sandbox
        .fake
        .respond_running(&[(88, &format!("{busy}/bin/tool"))]);

    let ran = sandbox.run_with(
        Script::piped().stdin(&plan(&[delete_entry(&busy, false)])),
        &["run", "-"],
    );

    ran.assert_status(ExitStatus::Success);
    let line =
        format!("- skipped (running process) {busy} (4.1 KB): process 88 runs {busy}/bin/tool");
    assert!(
        ran.stderr.lines().any(|shown| shown == line),
        "{}",
        ran.stderr
    );
    assert!(sandbox.exists(&format!("{busy}/bin/tool")));
}

#[test]
fn sudo_items_are_skipped_naming_why_when_sudo_fails() {
    let sandbox = Sandbox::new();
    let owned = format!("{CWD}/root-owned");
    sandbox.fake.add_file(format!("{owned}/f"), "x");
    sandbox.fake.chown(&owned, 0);

    let ran = sandbox.run_with(
        Script::piped().stdin(&plan(&[delete_entry(&owned, true)])),
        &["run", "-"],
    );

    ran.assert_status(ExitStatus::Success);
    let prefix = format!("- skipped (sudo refused) {owned} (4.1 KB): ");
    assert!(
        ran.stderr.lines().any(|shown| shown.starts_with(&prefix)),
        "{}",
        ran.stderr
    );
    assert!(sandbox.exists(&format!("{owned}/f")));
}

// exit status

#[test]
fn a_failed_item_makes_rosie_exit_non_zero() {
    let sandbox = Sandbox::new();
    let item = format!("{CWD}/stuck");
    sandbox.fake.add_file(format!("{item}/f"), "x");
    sandbox.fake.fail_on(
        format!("{item}/f"),
        Op::RemoveFile,
        ErrorKind::PermissionDenied,
    );

    let ran = sandbox.run_with(
        Script::piped().stdin(&plan(&[delete_entry(&item, false)])),
        &["run", "-"],
    );

    ran.assert_status(ExitStatus::Failed);
    assert!(
        ran.stderr.contains(&format!("failed {item}")),
        "{}",
        ran.stderr
    );
    assert!(ran.stderr.contains("failed: 1 item"), "{}", ran.stderr);
}

#[test]
fn a_plan_of_another_version_is_an_error() {
    let sandbox = Sandbox::new();

    let ran = sandbox.run_with(Script::piped().stdin("version = 2\n"), &["run", "-"]);

    ran.assert_status(ExitStatus::Failed);
    assert!(sandbox.removals().is_empty());
}

#[test]
fn usage_errors_exit_with_the_usage_status() {
    let sandbox = Sandbox::new();

    for args in [
        &["scan", "--only", "node-modules", "caches"][..],
        &["rules", "--aggressive"],
        &["scan", "tree", "--verbose"],
        &["scan", "app", "X.app", "--only", "node-modules"],
        &["scan", "app", "X.app", "--enter-bundles"],
        &["clean", "orphans", "--enter-placeholders"],
        &["clean", "tree", "--sh"],
        &["clean", "tree", "--toml"],
        &["scan", "tree", "--toml", "--sh"],
        &["scan", "tree", "--format=sh", "--sh"],
        &["scan", "tree", "--format=yaml"],
        &["frobnicate"],
    ] {
        let ran = sandbox.run(args);
        ran.assert_status(ExitStatus::Usage);
    }
}

#[test]
fn help_and_version_print_on_stdout_and_succeed() {
    let sandbox = Sandbox::new();

    let help = sandbox.run(&["--help"]);
    let version = sandbox.run(&["--version"]);

    help.assert_status(ExitStatus::Success);
    version.assert_status(ExitStatus::Success);
    assert!(help.stdout.contains("clean"), "{}", help.stdout);
    assert!(!help.stdout.contains("__elevated"), "{}", help.stdout);
    assert_eq!(
        version.stdout.trim(),
        format!("rosie {}", env!("CARGO_PKG_VERSION"))
    );
}

// scan output and flags

#[test]
fn scan_prints_the_plan_on_stdout_and_the_stats_on_stderr() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);

    ran.assert_status(ExitStatus::Success);
    assert!(ran.stdout.starts_with("# rosie plan."), "{}", ran.stdout);
    assert!(
        ran.stdout
            .contains(&format!("path = \"{CWD}/app/node_modules\""))
    );
    assert!(ran.stderr.contains("clean: 1 item"), "{}", ran.stderr);
    assert!(!ran.stdout.contains("clean: 1 item"));
    assert!(sandbox.removals().is_empty());
}

#[test]
fn plan_is_an_alias_of_scan() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));

    let scanned = sandbox.run(&["scan", "tree"]);
    let planned = sandbox.run(&["plan", "tree"]);

    planned.assert_status(ExitStatus::Success);
    assert_eq!(planned.stdout, scanned.stdout);
}

#[test]
fn scan_prints_the_plan_listing_on_a_terminal_and_toml_otherwise() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));

    let terminal = sandbox.run(&["scan", "tree", "."]);
    let piped = sandbox.run_with(Script::piped(), &["scan", "tree", "."]);

    terminal.assert_status(ExitStatus::Success);
    assert!(
        terminal.stdout.starts_with(LISTED_APP),
        "{}",
        terminal.stdout
    );
    assert!(
        !terminal.stdout.contains("[[delete]]"),
        "{}",
        terminal.stdout
    );
    piped.assert_status(ExitStatus::Success);
    assert!(
        piped.stdout.starts_with("# rosie plan."),
        "{}",
        piped.stdout
    );
}

#[test]
fn a_format_flag_overrides_the_terminal_default() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));
    let terminal = |flag: &str| sandbox.run(&["scan", "tree", ".", flag]).stdout;
    let piped = |flag: &str| {
        sandbox
            .run_with(Script::piped(), &["scan", "tree", ".", flag])
            .stdout
    };

    let toml = terminal("--toml");
    let format_toml = terminal("--format=toml");
    let format_sh = terminal("--format=sh");
    let list = piped("--format=list");

    assert!(toml.starts_with("# rosie plan."), "{toml}");
    assert_eq!(format_toml, toml);
    assert!(format_sh.starts_with("#!/bin/bash"), "{format_sh}");
    assert!(list.starts_with(LISTED_APP), "{list}");
}

#[test]
fn clean_shows_the_plan_listing_before_asking() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run_with(Script::terminal().answer("n"), &["clean", "tree", "."]);

    assert!(ran.stdout.starts_with(LISTED_APP), "{}", ran.stdout);
    assert!(!ran.stdout.contains("[[delete]]"), "{}", ran.stdout);
    assert!(sandbox.removals().is_empty());
}

#[test]
fn sh_prints_the_plan_as_a_shell_script() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", ".", "--sh"]);

    ran.assert_status(ExitStatus::Success);
    assert!(ran.stdout.starts_with("#!/bin/bash"), "{}", ran.stdout);
    assert!(ran.stdout.contains(&format!("{CWD}/app/node_modules")));
}

#[test]
fn tree_takes_a_wildcard_folder_and_refuses_one_matching_nothing() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/web-a"));
    sandbox.node_project(&format!("{CWD}/lib"));

    let matched = sandbox.run(&["scan", "tree", "WEB-*", "--toml"]);
    let nothing = sandbox.run(&["scan", "nope-*"]);

    matched.assert_status(ExitStatus::Success);
    assert!(
        matched
            .stdout
            .contains(&format!("{CWD}/web-a/node_modules")),
        "{}",
        matched.stdout
    );
    assert!(!matched.stdout.contains("lib"), "{}", matched.stdout);
    nothing.assert_status(ExitStatus::Usage);
    assert!(
        nothing.stderr.contains("no folder matches"),
        "{}",
        nothing.stderr
    );
}

#[test]
fn a_malformed_path_pattern_is_a_usage_error() {
    let sandbox = Sandbox::new();

    for args in [
        &["scan", "tree", "web[1]*"][..],
        &["scan", "app", "/Applications/X{a,b}*.app"],
    ] {
        let ran = sandbox.run(args);
        ran.assert_status(ExitStatus::Usage);
        assert!(ran.stderr.contains("only `*` and `?`"), "{}", ran.stderr);
    }
}

#[test]
fn only_limits_the_scan_to_the_named_rules() {
    let sandbox = Sandbox::new();
    sandbox.add_rules("cargo.toml", CARGO_RULE);
    sandbox.node_project(&format!("{CWD}/app"));
    sandbox.fake.add_file(format!("{CWD}/app/Cargo.toml"), "");
    sandbox
        .fake
        .add_file(format!("{CWD}/app/target/debug/app"), "x");

    let all = sandbox.run(&["scan", "tree", ".", "--toml"]);
    let only = sandbox.run(&["scan", "tree", ".", "--toml", "--only", "cargo-target"]);
    let wildcard = sandbox.run(&["scan", "tree", ".", "--toml", "--only", "*/cargo-*"]);
    let unknown = sandbox.run(&["scan", "tree", ".", "--toml", "--only", "nope"]);

    assert!(all.stdout.contains("node_modules") && all.stdout.contains("target"));
    assert_eq!(wildcard.stdout, only.stdout);
    only.assert_status(ExitStatus::Success);
    assert!(
        only.stdout.contains(&format!("{CWD}/app/target")),
        "{}",
        only.stdout
    );
    assert!(!only.stdout.contains("node_modules"), "{}", only.stdout);
    unknown.assert_status(ExitStatus::Failed);
    assert!(unknown.stderr.contains("nope"), "{}", unknown.stderr);
}

#[test]
fn aggressive_cleans_the_aggressive_command_in_place_of_the_normal_one() {
    let sandbox = Sandbox::new();
    let docker = "[rules.docker]\nstrategy = \"tool\"\ncmd = \"docker system prune --force\"\ncmd_aggressive = \"docker system prune --all --force\"\n";
    sandbox.add_rules("docker.toml", docker);

    let normal = sandbox.run(&["scan", "caches", "--toml"]);
    let aggressive = sandbox.run(&["scan", "caches", "--toml", "--aggressive"]);

    assert!(normal.stderr.contains("clean: 1 item"), "{}", normal.stderr);
    assert!(normal.stderr.contains("skip (aggressive): 1 item"));
    assert!(
        aggressive
            .stdout
            .contains("cmd = \"docker system prune --all --force\""),
        "{}",
        aggressive.stdout
    );
    assert!(
        aggressive.stderr.contains("clean: 1 item"),
        "{}",
        aggressive.stderr
    );
    assert!(
        !aggressive.stderr.contains("keep (aggressive"),
        "{}",
        aggressive.stderr
    );
}

// first run and pack age

fn default_source() -> Vec<u8> {
    Tarball::github()
        .dir(&format!("{TOP}/{RULES}"))
        .file(
            &format!("{TOP}/{RULES}/node.toml"),
            cli_fixture::NODE_RULE.as_bytes(),
        )
        .file(
            &format!("{TOP}/{CONFIG}"),
            format!("roots = [\"{HOME}\"]\n").as_bytes(),
        )
        .gzip()
}

#[test]
fn a_first_run_pulls_the_default_pack_seeds_the_config_and_proceeds() {
    let sandbox = Sandbox::bare().with_net(Canned::serving(ROSIE_URL, default_source()));
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);
    let first_requests = sandbox.net.requested();

    ran.assert_status(ExitStatus::Success);
    assert_eq!(
        first_requests,
        [ROSIE_URL],
        "one download seeds and installs"
    );
    assert!(
        ran.stderr.contains("pulled chakrit/rosie"),
        "{}",
        ran.stderr
    );
    assert!(
        ran.stderr.contains(&format!("created {CONFIG_FILE}")),
        "{}",
        ran.stderr
    );
    assert_eq!(sandbox.file(CONFIG_FILE), format!("roots = [\"{HOME}\"]\n"));
    assert!(
        ran.stdout.contains(&format!("{CWD}/app/node_modules")),
        "{}",
        ran.stdout
    );

    let again = sandbox.run(&["scan", "tree", ".", "--toml"]);
    again.assert_status(ExitStatus::Success);
    assert!(!again.stderr.contains("pulled"), "{}", again.stderr);
    assert_eq!(
        sandbox.net.requested(),
        first_requests,
        "the second run downloads nothing"
    );
}

/// `docs/spec/safety.md#roots`: the first run writes the default config before checking
/// its roots, so the commands that fix a root failing on this machine work right away.
#[test]
fn a_first_run_with_a_seeded_root_through_a_symlink_writes_the_config_and_can_be_fixed() {
    let seeded = format!("roots = [\"{HOME}\", \"~/.cargo/registry\"]\n");
    let source = Tarball::github()
        .dir(&format!("{TOP}/{RULES}"))
        .file(
            &format!("{TOP}/{RULES}/node.toml"),
            cli_fixture::NODE_RULE.as_bytes(),
        )
        .file(&format!("{TOP}/{CONFIG}"), seeded.as_bytes())
        .gzip();
    let sandbox = Sandbox::bare().with_net(Canned::serving(ROSIE_URL, source));
    sandbox
        .fake
        .add_dir(format!("{HOME}/dotfiles/cargo/.cargo/registry"));
    sandbox
        .fake
        .add_symlink(format!("{HOME}/.cargo"), "dotfiles/cargo/.cargo");
    sandbox.node_project(&format!("{CWD}/app"));

    let first = sandbox.run(&["scan", "tree", ".", "--toml"]);
    let written = sandbox.file(CONFIG_FILE);
    let fixed = sandbox.run(&["config", "set", "walk.enter_links", "roots"]);
    let after = sandbox.run(&["scan", "tree", ".", "--toml"]);

    first.assert_status(ExitStatus::Failed);
    assert_eq!(written, seeded);
    for hint in [
        "rosie config set walk.enter_links roots".to_owned(),
        "rosie roots remove ~/.cargo/registry".to_owned(),
        format!("rosie roots add {HOME}/dotfiles/cargo/.cargo/registry"),
    ] {
        assert!(first.stderr.contains(&hint), "{hint}\n{}", first.stderr);
    }
    assert!(first.stdout.is_empty(), "{}", first.stdout);
    fixed.assert_status(ExitStatus::Success);
    after.assert_status(ExitStatus::Success);
    assert!(
        after.stdout.contains(&format!("{CWD}/app/node_modules")),
        "{}",
        after.stdout
    );
}

#[test]
fn an_offline_first_run_stops_with_the_reason() {
    let sandbox = Sandbox::bare();
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", "."]);

    ran.assert_status(ExitStatus::Failed);
    assert!(ran.stderr.contains("cannot download"), "{}", ran.stderr);
    assert!(ran.stderr.contains("unreachable"), "{}", ran.stderr);
    assert!(ran.stdout.is_empty());
}

#[test]
fn no_pack_present_makes_the_next_run_auto_pull() {
    let sandbox = Sandbox::bare().with_net(Canned::serving(ROSIE_URL, default_source()));
    sandbox.write_config(&format!("roots = [\"{HOME}\"]\n"));
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", ".", "--toml"]);

    ran.assert_status(ExitStatus::Success);
    assert_eq!(
        sandbox.net.requested(),
        [ROSIE_URL],
        "one download pulls the pack"
    );
    assert!(
        ran.stderr.contains("pulled chakrit/rosie"),
        "{}",
        ran.stderr
    );
    assert!(
        ran.stdout.contains(&format!("{CWD}/app/node_modules")),
        "{}",
        ran.stdout
    );
}

#[test]
fn no_pack_present_while_offline_stops_with_the_reason() {
    let sandbox = Sandbox::bare();
    sandbox.write_config(&format!("roots = [\"{HOME}\"]\n"));
    sandbox.node_project(&format!("{CWD}/app"));

    let ran = sandbox.run(&["scan", "tree", "."]);

    ran.assert_status(ExitStatus::Failed);
    assert!(ran.stderr.contains("cannot download"), "{}", ran.stderr);
    assert!(ran.stderr.contains("unreachable"), "{}", ran.stderr);
    assert!(ran.stdout.is_empty());
}

#[test]
fn rules_six_months_old_draw_the_age_warning() {
    let fresh = Sandbox::new().at_time(at(NOW + 5 * MONTH.as_secs()));
    let old = Sandbox::new().at_time(at(NOW + 7 * MONTH.as_secs()));

    let fresh = fresh.run(&["scan", "tree", "."]);
    let old = old.run(&["scan", "tree", "."]);

    assert!(!fresh.stderr.contains("months old"), "{}", fresh.stderr);
    assert!(
        old.stderr
            .contains("Your rules are 7 months old, consider rosie rules pull to update"),
        "{}",
        old.stderr
    );
}

// system tool versions

#[test]
fn an_untested_tool_version_warns_and_the_scan_goes_on() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));
    let lsof_version = SystemTool::LSOF.argv().arg("-v");
    sandbox.fake.respond(
        lsof_version,
        CommandOutput {
            exit: Exit::Code(0),
            stdout: b"lsof version information:\n    revision: 4.99\n".to_vec(),
            stderr: Vec::new(),
        },
    );

    let ran = sandbox.run(&["scan", "tree", "."]);

    ran.assert_status(ExitStatus::Success);
    assert!(ran.stdout.contains("node_modules"), "{}", ran.stdout);
    let warnings: Vec<&str> = ran
        .stderr
        .lines()
        .filter(|line| line.starts_with("! "))
        .collect();
    assert_eq!(
        warnings,
        ["! /usr/sbin/lsof is version 4.99; rosie was tested with 4.91"],
        "{}",
        ran.stderr
    );
}

/// `docs/spec/cli.md#errors`: a typed path outside the roots names both ways to allow it.
#[test]
fn an_app_outside_the_roots_is_refused_with_the_roots_hints() {
    let sandbox = Sandbox::with_roots(&[CWD]);
    sandbox.install_app("/Users/me/Apps/X.app", "com.foo.X", "X");

    let ran = sandbox.run(&["scan", "app", "/Users/me/Apps/X.app"]);

    ran.assert_status(ExitStatus::Failed);
    assert!(
        ran.stderr.contains(
            "outside the allowed roots\n  \
             to allow just it:\n    \
             rosie roots add /Users/me/Apps/X.app\n  \
             or to allow its folder:\n    \
             rosie roots add /Users/me/Apps\n"
        ),
        "{}",
        ran.stderr
    );
}

// a folder in place of a mode or command (`docs/spec/cli.md#modes`)

#[test]
fn a_folder_in_place_of_a_mode_or_command_is_scanned_as_tree() {
    let sandbox = Sandbox::new();
    sandbox.node_project(&format!("{CWD}/app"));
    let declined = || Script::terminal().answer("n");

    let scanned = sandbox.run(&["scan", "app"]);
    let scanned_flagged = sandbox.run(&["scan", ".", "--aggressive"]);
    let cleaned = sandbox.run_with(declined(), &["clean", "."]);
    let bare = sandbox.run_with(declined(), &["."]);
    let bare_flagged = sandbox.run_with(declined(), &["../src", "--aggressive"]);
    let piped = sandbox.run_with(Script::piped(), &["scan", ".", "--toml"]);

    for ran in [scanned_flagged, cleaned, bare, bare_flagged] {
        assert!(ran.stdout.starts_with(LISTED_APP), "{}", ran.stdout);
    }
    // `app` names the mode, never the folder.
    assert!(
        !scanned.stdout.contains("node_modules"),
        "{}",
        scanned.stdout
    );
    assert!(
        piped.stdout.starts_with("# rosie plan."),
        "{}",
        piped.stdout
    );
    assert!(sandbox.removals().is_empty());
}

#[test]
fn a_word_naming_no_command_mode_or_folder_lists_what_it_could_mean() {
    let sandbox = Sandbox::new();

    let bare = sandbox.run(&["scna"]);
    let scan = sandbox.run(&["scan", "cachse"]);

    bare.assert_status(ExitStatus::Usage);
    assert_eq!(
        bare.stderr,
        "✗ no command or folder named scna\n  \
            did you mean:\n    \
            rosie scan\n  \
            or to clean a folder:\n    \
            rosie <dir>\n  \
            or another mode:\n    \
            rosie clean caches\n    \
            rosie clean app\n    \
            rosie clean orphans\n"
    );
    scan.assert_status(ExitStatus::Usage);
    assert_eq!(
        scan.stderr,
        "✗ no command or folder named cachse\n  \
            did you mean:\n    \
            rosie scan caches\n  \
            or to scan a folder:\n    \
            rosie scan <dir>\n  \
            or another mode:\n    \
            rosie scan caches\n    \
            rosie scan app\n    \
            rosie scan orphans\n"
    );
}

#[test]
fn a_missing_folder_named_after_tree_is_only_missing() {
    let sandbox = Sandbox::new();

    let ran = sandbox.run(&["scan", "tree", "scna"]);

    ran.assert_status(ExitStatus::Failed);
    assert_eq!(ran.stderr, format!("✗ {CWD}/scna does not exist\n"));
}

#[test]
fn a_parse_error_carries_the_error_marker() {
    let sandbox = Sandbox::new();

    let ran = sandbox.run(&["scan", "--bogus"]);

    ran.assert_status(ExitStatus::Usage);
    assert!(
        ran.stderr.starts_with("✗ unexpected argument '--bogus'"),
        "{}",
        ran.stderr
    );
}

// app modes on Linux (`docs/spec/app.md`)

/// `docs/spec/app.md`: app modes are not available on Linux, refused as a usage error.
#[test]
fn on_linux_app_modes_are_refused() {
    let sandbox = Sandbox::new();
    sandbox.fake.run_on_linux();

    for args in [
        &["scan", "orphans"][..],
        &["scan", "app", "Foo"],
        &["scan", "Foo.app"],
        &["clean", "orphans"],
        &["clean", "app", "Foo"],
        &["Foo.app"],
    ] {
        let ran = sandbox.run_with(Script::terminal(), args);

        ran.assert_status(ExitStatus::Usage);
        assert!(
            ran.stderr.contains("app modes are not available on Linux"),
            "{args:?}: {}",
            ran.stderr
        );
    }
}

/// An app mode on Linux is refused before rosie downloads or writes anything for it.
#[test]
fn on_linux_an_app_mode_is_refused_before_the_first_run_setup() {
    let sandbox = Sandbox::bare();
    sandbox.fake.run_on_linux();

    let ran = sandbox.run(&["scan", "orphans"]);

    ran.assert_status(ExitStatus::Usage);
    assert!(
        ran.stderr.contains("app modes are not available on Linux"),
        "{}",
        ran.stderr
    );
    assert!(!sandbox.fake.exists(CONFIG_FILE));
}

/// `docs/spec/plan.md`: on Linux, where app modes are not available, a plan holding app
/// steps is refused before anything runs.
#[test]
fn on_linux_a_plan_with_app_steps_is_refused() {
    let sandbox = Sandbox::new();
    sandbox.fake.run_on_linux();
    let forget = "[[forget]]\npackage = \"com.example.tool\"\nstatus = \"clean\"\n";

    let ran = sandbox.run_with(Script::piped().stdin(&plan(&[forget.to_owned()])), &["run", "-"]);

    ran.assert_status(ExitStatus::Usage);
    assert!(
        ran.stderr.contains("app modes are not available on Linux"),
        "{}",
        ran.stderr
    );
}
