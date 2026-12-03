use binnacle::{extract, find_step, Envelope, STEPS};

#[test]
fn pointer_extracts_envelope_fields() {
    let env = Envelope {
        step: 6,
        tool: "keel".into(),
        binary: None,
        exit_code: Some(0),
        passed: true,
        stdout: "hi".into(),
        stderr: String::new(),
    };
    let get = |p: &str| extract(&env, p).expect("envelope serializes");
    assert_eq!(get("/passed").as_deref(), Some("true"));
    assert_eq!(get("/exit_code").as_deref(), Some("0"));
    assert_eq!(get("/stdout").as_deref(), Some("hi"));
    assert_eq!(get("/binary").as_deref(), Some("null"));
    assert!(get("/nope").is_none());
    assert!(get("passed").is_none());
}

fn stub_root(name: &str) -> std::path::PathBuf {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let bin_dir = root.join("keel").join("target").join("release");
    std::fs::create_dir_all(&bin_dir).expect("create stub dir");
    let stub = bin_dir.join(format!("keel{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_binnacle"), stub).expect("copy stub binary");
    root
}

fn binnacle(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_binnacle"))
        .arg("--root")
        .arg(root)
        .args(args)
        .output()
        .expect("binnacle binary should launch")
}

#[test]
fn pointer_through_binary_prints_field_and_keeps_exit_code() {
    let root = stub_root("pointer_exit_code");

    let ok = binnacle(&root, &["run", "--pointer", "/passed", "keel", "table"]);
    assert_eq!(String::from_utf8_lossy(&ok.stdout).trim(), "true");
    assert_eq!(ok.status.code(), Some(0));

    let fail = binnacle(&root, &["run", "--pointer", "/exit_code", "keel"]);
    assert_eq!(String::from_utf8_lossy(&fail.stdout).trim(), "2");
    assert_eq!(fail.status.code(), Some(1));
}

#[test]
fn pointer_not_found_through_binary_exits_2() {
    let root = stub_root("pointer_not_found");
    let out = binnacle(&root, &["run", "--pointer", "/nope", "keel", "table"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert!(String::from_utf8_lossy(&out.stderr).contains("not found"));
}

#[test]
fn pointer_flag_without_value_is_usage_error() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_binnacle"))
        .args(["run", "--pointer"])
        .output()
        .expect("binnacle binary should launch");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn fifteen_unique_steps_map_to_unique_tools() {
    assert_eq!(STEPS.len(), 15);
    for (i, s) in STEPS.iter().enumerate() {
        assert_eq!(usize::from(s.step), i + 1);
        assert_eq!(STEPS.iter().filter(|o| o.tool == s.tool).count(), 1);
    }
}

#[test]
fn resolves_by_name_or_step_number() {
    assert_eq!(find_step("keel").map(|s| s.step), Some(6));
    assert_eq!(find_step("5").map(|s| s.tool), Some("tide-rill"));
    assert!(find_step("nope").is_none());
}

#[test]
fn missing_binary_is_an_error_not_a_pass() {
    let r = binnacle::run_tool(std::path::Path::new("does-not-exist"), "keel", &[]);
    assert!(r.is_err());
}

// ---------------------------------------------------------------------------
// Discovery and envelope tests, built on fake tool binaries in a temp dir.
// ---------------------------------------------------------------------------

use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Mutex;
use std::{fs, process};

#[cfg(unix)]
use binnacle::{doctor, find_binary};
use binnacle::{find_tool_dir, run_tool};

/// Serialises tests that write and then execute fake binaries. Without it, a
/// concurrent fork can inherit a still-open write handle and make `exec` fail
/// with "Text file busy" on Linux.
#[cfg(unix)]
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

/// A fresh, empty temp directory unique to this process and test.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("binnacle-test-{}-{name}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

/// Create `<root>/<tool>/target/release/<tool>` as a shell script that echoes
/// its arguments and exits with `code` (except `--help`, which exits 0 when
/// `help_ok` is true and 1 otherwise).
#[cfg(unix)]
fn fake_tool(root: &Path, tool: &str, code: i32, help_ok: bool) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let dir = root.join(tool).join("target").join("release");
    fs::create_dir_all(&dir).expect("create bin dir");
    let bin = dir.join(tool);
    let help_code = i32::from(!help_ok);
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"--help\" ]; then exit {help_code}; fi\necho \"args:$*\"\necho oops >&2\nexit {code}\n"
    );
    fs::write(&bin, script).expect("write script");
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).expect("chmod");
    bin
}

#[test]
fn find_tool_dir_checks_all_four_layouts() {
    let root = scratch("tool-dir");

    // Nothing exists yet.
    assert!(find_tool_dir(&root.join("work"), "keel").is_none());

    // <root>/<tool>
    fs::create_dir_all(root.join("a").join("keel")).expect("mkdir");
    assert_eq!(
        find_tool_dir(&root.join("a"), "keel"),
        Some(root.join("a").join("keel"))
    );

    // <root>/Tools/<tool>
    fs::create_dir_all(root.join("b").join("Tools").join("keel")).expect("mkdir");
    assert_eq!(
        find_tool_dir(&root.join("b"), "keel"),
        Some(root.join("b").join("Tools").join("keel"))
    );

    // <root>/../<tool>
    fs::create_dir_all(root.join("c").join("keel")).expect("mkdir");
    fs::create_dir_all(root.join("c").join("work")).expect("mkdir");
    assert_eq!(
        find_tool_dir(&root.join("c").join("work"), "keel"),
        Some(root.join("c").join("work").join("..").join("keel"))
    );

    // <root>/../Tools/<tool>
    fs::create_dir_all(root.join("d").join("Tools").join("keel")).expect("mkdir");
    fs::create_dir_all(root.join("d").join("work")).expect("mkdir");
    assert_eq!(
        find_tool_dir(&root.join("d").join("work"), "keel"),
        Some(
            root.join("d")
                .join("work")
                .join("..")
                .join("Tools")
                .join("keel")
        )
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
#[cfg(unix)]
fn find_binary_prefers_release_build_under_root() {
    let root = scratch("find-binary");
    let bin = fake_tool(&root, "keel", 0, true);
    assert_eq!(find_binary(&root, "keel"), Some(bin));
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[cfg(unix)]
fn run_tool_passes_on_exit_zero_and_forwards_args() {
    let _guard = SPAWN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = scratch("pass");
    fake_tool(&root, "keel", 0, true);

    let args = vec!["check".to_owned(), "--suite".to_owned()];
    let env = run_tool(&root, "keel", &args).expect("tool should run");

    assert_eq!(env.step, 6);
    assert_eq!(env.tool, "keel");
    assert_eq!(env.exit_code, Some(0));
    assert!(env.passed);
    assert!(env.binary.is_some());
    assert!(env.stdout.contains("args:check --suite"));
    assert!(env.stderr.contains("oops"));
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[cfg(unix)]
fn run_tool_fails_on_nonzero_exit_but_still_returns_envelope() {
    let _guard = SPAWN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = scratch("fail");
    fake_tool(&root, "keel", 3, true);

    let env = run_tool(&root, "keel", &[]).expect("a failing tool is still an envelope");

    assert_eq!(env.exit_code, Some(3));
    assert!(!env.passed);
    let _ = fs::remove_dir_all(&root);
}

#[test]
#[cfg(unix)]
fn run_tool_accepts_step_number() {
    let _guard = SPAWN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = scratch("by-number");
    fake_tool(&root, "keel", 0, true);

    let env = run_tool(&root, "6", &[]).expect("step number should resolve");
    assert_eq!(env.tool, "keel");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_tool_rejects_unknown_tool() {
    let err = run_tool(Path::new("."), "definitely-not-a-tool", &[])
        .err()
        .expect("unknown tool must be an error");
    assert!(err.contains("unknown tool or step"));
}

#[test]
#[cfg(unix)]
fn doctor_reports_responds_based_on_help_exit_code() {
    let _guard = SPAWN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let root = scratch("doctor");
    fake_tool(&root, "keel", 0, true);
    fake_tool(&root, "reval", 0, false);

    let rows = doctor(&root);
    assert_eq!(rows.len(), 15);

    let keel = rows.iter().find(|r| r.tool == "keel").expect("keel row");
    assert!(keel.binary.is_some());
    assert!(keel.responds);

    let reval = rows.iter().find(|r| r.tool == "reval").expect("reval row");
    assert!(reval.binary.is_some());
    assert!(
        !reval.responds,
        "--help exiting non-zero must not count as healthy"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn find_binary_preserves_prefix_and_profile_search_order() {
    let root = scratch("search-order");
    let exe = format!("keel{}", std::env::consts::EXE_SUFFIX);

    let tools_rel = root
        .join("Tools")
        .join("keel")
        .join("target")
        .join("release");
    fs::create_dir_all(&tools_rel).expect("mkdir Tools release");
    let tools_rel_bin = tools_rel.join(&exe);
    fs::write(&tools_rel_bin, b"stub").expect("write Tools release bin");
    assert_eq!(binnacle::find_binary(&root, "keel"), Some(tools_rel_bin));

    // Direct (<root>/<tool>) wins over <root>/Tools/<tool>, even if debug vs release.
    let direct_dbg = root.join("keel").join("target").join("debug");
    fs::create_dir_all(&direct_dbg).expect("mkdir direct debug");
    let direct_dbg_bin = direct_dbg.join(&exe);
    fs::write(&direct_dbg_bin, b"stub").expect("write direct debug bin");
    assert_eq!(binnacle::find_binary(&root, "keel"), Some(direct_dbg_bin));

    // Release wins over debug within the same prefix.
    let direct_rel = root.join("keel").join("target").join("release");
    fs::create_dir_all(&direct_rel).expect("mkdir direct release");
    let direct_rel_bin = direct_rel.join(&exe);
    fs::write(&direct_rel_bin, b"stub").expect("write direct release bin");
    assert_eq!(binnacle::find_binary(&root, "keel"), Some(direct_rel_bin));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn table_and_doctor_support_table_and_markdown_formats() {
    let root = stub_root("formats_cli");

    let tbl = binnacle(&root, &["table", "--format", "table"]);
    assert_eq!(tbl.status.code(), Some(0));
    let tbl_out = String::from_utf8_lossy(&tbl.stdout);
    assert!(tbl_out.contains("| Step | Tool      | Stage"));
    assert!(tbl_out.contains("|    6 | keel      | trajectory evals"));

    let md = binnacle(&root, &["table", "--format", "markdown"]);
    assert_eq!(md.status.code(), Some(0));
    let md_out = String::from_utf8_lossy(&md.stdout);
    assert!(md_out.contains("| Step | Tool | Stage |"));
    assert!(md_out.contains("| 15 | `tether` | close the loop |"));

    let doc_rows = vec![
        binnacle::DoctorRow {
            step: 1,
            tool: "reval",
            binary: Some("Tools/reval/target/release/reval".into()),
            responds: true,
        },
        binnacle::DoctorRow {
            step: 2,
            tool: "gild",
            binary: None,
            responds: false,
        },
    ];
    let doc_md =
        binnacle::format_doctor(&doc_rows, binnacle::OutputFormat::Markdown).expect("format md");
    assert!(doc_md.contains("| 1 | `reval` | ✅ Responding | `Tools/reval/target/release/reval` |"));
    assert!(doc_md.contains("| 2 | `gild` | ❌ Missing | - |"));

    let bad = binnacle(&root, &["table", "--format", "xml"]);
    assert_eq!(bad.status.code(), Some(2));
}

#[test]
fn build_missing_tools_fails_closed_when_compiler_errors() {
    let root = scratch("autobuild-fail");
    let keel_dir = root.join("keel");
    fs::create_dir_all(&keel_dir).expect("mkdir keel");
    fs::write(keel_dir.join("Cargo.toml"), "[package]\nname = \"keel\"\n")
        .expect("write Cargo.toml");

    // Passing the binnacle binary as a fake cargo executable causes `build --release`
    // to exit with usage code 2, proving fail-closed error propagation.
    let fake_cargo = Path::new(env!("CARGO_BIN_EXE_binnacle"));
    let err = binnacle::build_missing_tools_with(&root, fake_cargo)
        .expect_err("failed build must return Err");
    assert!(err.contains("cargo build --release failed for keel"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn version_flag_prints_package_version() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_binnacle"))
        .arg("--version")
        .output()
        .expect("binnacle --version should launch");
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("binnacle "));
}

#[test]
fn quiet_flag_suppresses_stdout_and_preserves_exit_codes() {
    let root = stub_root("quiet_flag");

    let ok = binnacle(&root, &["run", "--quiet", "keel", "table"]);
    assert_eq!(ok.status.code(), Some(0));
    assert_eq!(ok.stdout, b"");

    let fail = binnacle(&root, &["run", "-q", "keel"]);
    assert_eq!(fail.status.code(), Some(1));
    assert_eq!(fail.stdout, b"");
}

#[test]
fn completions_print_a_script_with_every_tool_for_each_shell() {
    let root = std::path::Path::new(".");
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let out = binnacle(root, &["completions", shell]);
        assert_eq!(out.status.code(), Some(0), "{shell}");
        assert!(out.stderr.is_empty(), "{shell} wrote to stderr");
        let text = String::from_utf8_lossy(&out.stdout);
        for step in &binnacle::STEPS {
            assert!(text.contains(step.tool), "{shell} lacks {}", step.tool);
        }
    }
}

#[test]
fn completions_usage_errors_exit_2_with_empty_stdout() {
    let root = std::path::Path::new(".");
    for args in [
        &["completions"][..],
        &["completions", "tcsh"],
        &["completions", "bash", "extra"],
    ] {
        let out = binnacle(root, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        // A partial script on stdout would be sourced by `source <(...)`.
        assert!(out.stdout.is_empty(), "{args:?} printed to stdout");
        assert!(!out.stderr.is_empty(), "{args:?} gave no error");
    }
}

/// Source the generated bash script and ask it to complete the last word of `words`.
#[cfg(unix)]
fn bash_complete(words: &[&str]) -> Vec<String> {
    let script = binnacle::completions::script(binnacle::completions::Shell::Bash);
    let program = format!(
        "{script}\nCOMP_WORDS=(\"$@\")\nCOMP_CWORD=$(($# - 1))\n_binnacle\nprintf '%s\\n' \"${{COMPREPLY[@]}}\"\n"
    );
    let out = std::process::Command::new("bash")
        .args(["-c", &program, "bash"])
        .args(words)
        .output()
        .expect("bash should launch");
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "bash failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
#[cfg(unix)]
fn bash_script_completes_tools_and_flags_like_the_parser_accepts_them() {
    let has = |words: &[&str], item: &str| bash_complete(words).iter().any(|c| c == item);

    assert!(has(&["binnacle", ""], "run"));
    assert!(has(&["binnacle", ""], "completions"));
    assert!(has(&["binnacle", ""], "--version"));
    assert_eq!(bash_complete(&["binnacle", "run", "ke"]), ["keel"]);
    assert!(has(&["binnacle", "--root", "/tmp", "run", ""], "tether"));
    assert!(has(
        &["binnacle", "run", "--pointer", "/passed", ""],
        "keel"
    ));
    assert!(!has(&["binnacle", "run", ""], "--root"));
    assert!(!has(&["binnacle", "run", ""], "--format"));

    // The --pointer value and engine arguments are not ours to complete.
    assert_eq!(
        bash_complete(&["binnacle", "run", "--pointer", ""]).len(),
        0
    );
    assert_eq!(bash_complete(&["binnacle", "run", "keel", ""]).len(), 0);
    assert_eq!(
        bash_complete(&["binnacle", "run", "keel", "--format", ""]).len(),
        0
    );

    assert_eq!(
        bash_complete(&["binnacle", "doctor", "--format", ""]),
        ["json", "table", "markdown"]
    );
    assert!(has(&["binnacle", "doctor", ""], "--build"));
    assert!(!has(&["binnacle", "table", ""], "--build"));
    assert!(has(&["binnacle", "completions", ""], "powershell"));
}
