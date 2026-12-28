//! Binnacle: the unified evaluator-agent orchestrator for the 15-tool `TideOS` evaluation stack.
//!
//! # Architecture
//! Binnacle follows the Unix philosophy of small, decoupled tools. It serves as the conductor
//! and CLI supervisor over 15 standalone, zero-FFI Rust evaluation engines (`reval`, `gild`,
//! `tessel`, `assay`, `keel`, etc.).
//!
//! Each engine is maintained as an independent repository under the [`TechTideOhio`](https://github.com/TechTideOhio)
//! organization. Engines can be executed standalone in CI or pre-commit hooks, or discovered and
//! orchestrated via `binnacle` to emit normalized JSON execution envelopes.

#![forbid(unsafe_code)]

use serde::Serialize;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const SEARCH_PREFIXES: [&[&str]; 4] = [&[], &["Tools"], &[".."], &["..", "Tools"]];
const BUILD_PROFILES: [&str; 2] = ["release", "debug"];

pub struct Step {
    pub step: u8,
    pub name: &'static str,
    pub tool: &'static str,
}

pub const STEPS: [Step; 15] = [
    Step {
        step: 1,
        name: "error analysis",
        tool: "reval",
    },
    Step {
        step: 2,
        name: "golden dataset",
        tool: "gild",
    },
    Step {
        step: 3,
        name: "synthetic dimensions",
        tool: "tessel",
    },
    Step {
        step: 4,
        name: "deterministic assertions",
        tool: "assay",
    },
    Step {
        step: 5,
        name: "retrieval vs generation",
        tool: "tide-rill",
    },
    Step {
        step: 6,
        name: "trajectory evals",
        tool: "keel",
    },
    Step {
        step: 7,
        name: "pass@k vs pass^k",
        tool: "temper",
    },
    Step {
        step: 8,
        name: "simulated users",
        tool: "parley",
    },
    Step {
        step: 9,
        name: "judge alignment",
        tool: "gavel",
    },
    Step {
        step: 10,
        name: "pairwise judge bias",
        tool: "poise",
    },
    Step {
        step: 11,
        name: "statistics",
        tool: "plumb",
    },
    Step {
        step: 12,
        name: "CI gate",
        tool: "weir",
    },
    Step {
        step: 13,
        name: "online evals",
        tool: "eddy",
    },
    Step {
        step: 14,
        name: "cost and latency",
        tool: "tare",
    },
    Step {
        step: 15,
        name: "close the loop",
        tool: "tether",
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputFormat {
    #[default]
    Json,
    Table,
    Markdown,
}

impl OutputFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "json" => Ok(Self::Json),
            "table" => Ok(Self::Table),
            "markdown" | "md" => Ok(Self::Markdown),
            other => Err(format!(
                "unknown output format '{other}' (expected json, table, or markdown)"
            )),
        }
    }
}

/// CI provider a starter workflow can be written for by `binnacle init`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CiProvider {
    #[default]
    Github,
}

impl CiProvider {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "github" => Ok(Self::Github),
            other => Err(format!("unknown CI provider '{other}' (expected github)")),
        }
    }

    /// Path of the starter workflow, relative to the repository root.
    #[must_use]
    pub fn workflow_path(self) -> &'static Path {
        match self {
            Self::Github => Path::new(".github/workflows/binnacle-eval.yml"),
        }
    }

    /// Contents of the starter workflow.
    #[must_use]
    pub fn workflow_template(self) -> &'static str {
        match self {
            Self::Github => GITHUB_WORKFLOW_TEMPLATE,
        }
    }
}

/// Starter GitHub Actions workflow written by `binnacle init --ci github`.
pub const GITHUB_WORKFLOW_TEMPLATE: &str = include_str!("../templates/binnacle-eval.yml");

/// Write the starter workflow for `ci` under the repository root `repo`, creating parent
/// directories as needed, and return its path.
///
/// Fails closed: an existing file is left untouched unless `force` is set.
pub fn init_workflow(repo: &Path, ci: CiProvider, force: bool) -> Result<PathBuf, String> {
    let path = repo.join(ci.workflow_path());
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if force {
        options.create(true).truncate(true);
    } else {
        // `create_new` refuses an existing file atomically, so nothing is overwritten
        // between a check and the write.
        options.create_new(true);
    }
    let mut file = options.open(&path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "{} already exists; pass --force to overwrite it",
                path.display()
            )
        } else {
            format!("could not write {}: {e}", path.display())
        }
    })?;
    std::io::Write::write_all(&mut file, ci.workflow_template().as_bytes())
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(path)
}

#[derive(Serialize)]
pub struct Envelope {
    pub step: u8,
    pub tool: String,
    pub binary: Option<String>,
    pub exit_code: Option<i32>,
    pub passed: bool,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Serialize)]
pub struct DoctorRow {
    pub step: u8,
    pub tool: &'static str,
    pub binary: Option<String>,
    pub responds: bool,
}

fn apply_prefix(root: &Path, prefix: &[&str]) -> PathBuf {
    prefix
        .iter()
        .fold(root.to_path_buf(), |acc, seg| acc.join(seg))
}

/// Detect the default workspace tools root relative to the current directory.
#[must_use]
pub fn detect_root() -> PathBuf {
    for prefix in SEARCH_PREFIXES {
        let base = if prefix.is_empty() {
            PathBuf::from(".")
        } else {
            prefix.iter().fold(PathBuf::new(), |acc, seg| acc.join(seg))
        };
        if base.join("reval").is_dir() {
            return base;
        }
    }
    PathBuf::from(".")
}

#[must_use]
pub fn find_step(tool: &str) -> Option<&'static Step> {
    STEPS
        .iter()
        .find(|s| s.tool == tool || s.step.to_string() == tool)
}

/// Locate tool root directory under `<root>/<tool>`, `<root>/Tools/<tool>`, `<root>/../<tool>`, or `<root>/../Tools/<tool>`.
#[must_use]
pub fn find_tool_dir(root: &Path, tool: &str) -> Option<PathBuf> {
    for prefix in SEARCH_PREFIXES {
        let candidate = apply_prefix(root, prefix).join(tool);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Locate a built binary under `<root>/<tool>/target/{release,debug}`, sibling paths,
/// current executable's directory, `~/.cargo/bin`, or system `PATH`.
#[must_use]
pub fn find_binary(root: &Path, tool: &str) -> Option<PathBuf> {
    let exe = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    let mut candidates = Vec::with_capacity(SEARCH_PREFIXES.len() * BUILD_PROFILES.len() + 3);
    for prefix in SEARCH_PREFIXES {
        let target_dir = apply_prefix(root, prefix).join(tool).join("target");
        for profile in BUILD_PROFILES {
            candidates.push(target_dir.join(profile).join(&exe));
        }
    }

    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(bin_dir) = current_exe.parent() {
            candidates.push(bin_dir.join(&exe));
        }
    }

    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        candidates.push(PathBuf::from(home).join(".cargo").join("bin").join(&exe));
    }
    if let Some(cargo_home) = std::env::var_os("CARGO_HOME") {
        candidates.push(PathBuf::from(cargo_home).join("bin").join(&exe));
    }

    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(found);
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(&exe);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    None
}

/// Run a tool's own CLI and wrap the result. `passed` is true only for exit code 0.
/// Automatically executes within the tool's root directory if discovered, ensuring
/// relative fixture paths resolve seamlessly.
pub fn run_tool(root: &Path, tool: &str, args: &[String]) -> Result<Envelope, String> {
    let step = find_step(tool).ok_or_else(|| format!("unknown tool or step: {tool}"))?;
    let bin = find_binary(root, step.tool)
        .ok_or_else(|| format!("{} is not built under {}", step.tool, root.display()))?;

    let mut cmd = Command::new(&bin);
    if let Some(tool_dir) = find_tool_dir(root, step.tool) {
        cmd.current_dir(tool_dir);
    }
    cmd.args(args);

    let out = cmd
        .output()
        .map_err(|e| format!("could not launch {}: {e}", step.tool))?;
    Ok(Envelope {
        step: step.step,
        tool: step.tool.to_owned(),
        binary: Some(bin.display().to_string()),
        exit_code: out.status.code(),
        passed: out.status.success(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// Look up a JSON Pointer in the envelope.
/// Strings are returned without quotes; other values as JSON text.
/// Returns `Ok(None)` when the pointer matches nothing.
pub fn extract(env: &Envelope, pointer: &str) -> Result<Option<String>, String> {
    let v = serde_json::to_value(env).map_err(|e| format!("could not serialize envelope: {e}"))?;
    Ok(v.pointer(pointer).map(|found| {
        found
            .as_str()
            .map_or_else(|| found.to_string(), str::to_owned)
    }))
}

/// Compile any missing local sibling tools using the specified `cargo` executable.
/// Fails closed if any discovered local crate fails to compile.
pub fn build_missing_tools_with(
    root: &Path,
    cargo_bin: &Path,
) -> Result<Vec<&'static str>, String> {
    let mut built = Vec::new();
    for step in &STEPS {
        if find_binary(root, step.tool).is_some() {
            continue;
        }
        let Some(tool_dir) = find_tool_dir(root, step.tool) else {
            continue;
        };
        if !tool_dir.join("Cargo.toml").is_file() {
            continue;
        }
        let out = Command::new(cargo_bin)
            .args(["build", "--release"])
            .current_dir(&tool_dir)
            .output()
            .map_err(|e| {
                format!(
                    "could not launch cargo to build {} in {}: {e}",
                    step.tool,
                    tool_dir.display()
                )
            })?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "cargo build --release failed for {} in {}:\n{}",
                step.tool,
                tool_dir.display(),
                stderr.trim()
            ));
        }
        built.push(step.tool);
    }
    Ok(built)
}

/// Compile any missing local sibling tools with `cargo build --release`.
pub fn build_missing_tools(root: &Path) -> Result<Vec<&'static str>, String> {
    build_missing_tools_with(root, Path::new("cargo"))
}

/// Check every step has a built binary that launches with `--help`.
#[must_use]
pub fn doctor(root: &Path) -> Vec<DoctorRow> {
    STEPS
        .iter()
        .map(|s| {
            let binary = find_binary(root, s.tool);
            let responds = binary
                .as_ref()
                .and_then(|b| Command::new(b).arg("--help").output().ok())
                .is_some_and(|o| o.status.success());
            DoctorRow {
                step: s.step,
                tool: s.tool,
                binary: binary.map(|b| b.display().to_string()),
                responds,
            }
        })
        .collect()
}

/// Render the 15-step evaluation table in JSON, aligned ASCII table, or Markdown format.
pub fn format_steps(format: OutputFormat) -> Result<String, String> {
    match format {
        OutputFormat::Json => {
            let rows: Vec<_> = STEPS
                .iter()
                .map(|s| serde_json::json!({"step": s.step, "name": s.name, "tool": s.tool}))
                .collect();
            serde_json::to_string_pretty(&rows)
                .map_err(|e| format!("could not serialize step table: {e}"))
        }
        OutputFormat::Table => {
            let mut out = String::new();
            let border = "+------+-----------+--------------------------+";
            let _ = writeln!(out, "{border}");
            let _ = writeln!(out, "| Step | Tool      | Stage                    |");
            let _ = writeln!(out, "{border}");
            for s in &STEPS {
                let _ = writeln!(out, "| {:>4} | {:<9} | {:<24} |", s.step, s.tool, s.name);
            }
            let _ = write!(out, "{border}");
            Ok(out)
        }
        OutputFormat::Markdown => {
            let mut out = String::new();
            let _ = writeln!(out, "| Step | Tool | Stage |");
            let _ = writeln!(out, "|---:|---|---|");
            for (idx, s) in STEPS.iter().enumerate() {
                if idx + 1 == STEPS.len() {
                    let _ = write!(out, "| {} | `{}` | {} |", s.step, s.tool, s.name);
                } else {
                    let _ = writeln!(out, "| {} | `{}` | {} |", s.step, s.tool, s.name);
                }
            }
            Ok(out)
        }
    }
}

/// Render `doctor` healthcheck rows in JSON, aligned ASCII table, or Markdown format.
pub fn format_doctor(rows: &[DoctorRow], format: OutputFormat) -> Result<String, String> {
    match format {
        OutputFormat::Json => serde_json::to_string_pretty(rows)
            .map_err(|e| format!("could not serialize doctor report: {e}")),
        OutputFormat::Table => {
            let bin_width = rows
                .iter()
                .map(|r| r.binary.as_deref().unwrap_or("-").len())
                .max()
                .unwrap_or(6)
                .max(6);
            let border = format!(
                "+------+-----------+------------+-{}-+",
                "-".repeat(bin_width)
            );
            let mut out = String::new();
            let _ = writeln!(out, "{border}");
            let _ = writeln!(
                out,
                "| Step | Tool      | Status     | {:<width$} |",
                "Binary",
                width = bin_width
            );
            let _ = writeln!(out, "{border}");
            for r in rows {
                let status = if r.responds { "Responding" } else { "Missing" };
                let bin = r.binary.as_deref().unwrap_or("-");
                let _ = writeln!(
                    out,
                    "| {:>4} | {:<9} | {:<10} | {:<width$} |",
                    r.step,
                    r.tool,
                    status,
                    bin,
                    width = bin_width
                );
            }
            let _ = write!(out, "{border}");
            Ok(out)
        }
        OutputFormat::Markdown => {
            let mut out = String::new();
            let _ = writeln!(out, "| Step | Tool | Status | Binary |");
            let _ = writeln!(out, "|---:|---|---|---|");
            for (idx, r) in rows.iter().enumerate() {
                let status = if r.responds {
                    "✅ Responding"
                } else {
                    "❌ Missing"
                };
                let bin = r
                    .binary
                    .as_deref()
                    .map_or_else(|| "-".to_owned(), |b| format!("`{b}`"));
                if idx + 1 == rows.len() {
                    let _ = write!(out, "| {} | `{}` | {} | {} |", r.step, r.tool, status, bin);
                } else {
                    let _ = writeln!(out, "| {} | `{}` | {} | {} |", r.step, r.tool, status, bin);
                }
            }
            Ok(out)
        }
    }
}
