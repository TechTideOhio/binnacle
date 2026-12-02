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
    Sarif,
}

impl OutputFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw {
            "json" => Ok(Self::Json),
            "table" => Ok(Self::Table),
            "markdown" | "md" => Ok(Self::Markdown),
            "sarif" => Ok(Self::Sarif),
            other => Err(format!(
                "unknown output format '{other}' (expected json, table, markdown, or sarif)"
            )),
        }
    }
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
        OutputFormat::Sarif => Err(
            "the step table has no SARIF form (SARIF reports findings); use `binnacle doctor --format sarif`"
                .to_owned(),
        ),
    }
}

/// SARIF schema URL emitted in the `$schema` property.
const SARIF_SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";

/// Repository-relative file that SARIF results are attached to. GitHub Code Scanning
/// expects every result to carry a location, but a missing or unresponsive engine has no
/// source file of its own, so findings are anchored to the repository README.
const SARIF_LOCATION_URI: &str = "README.md";

/// Build a SARIF 2.1.0 document from `doctor` healthcheck rows.
///
/// One rule is declared per evaluation engine (`binnacle/<tool>`). Each engine that is
/// missing or does not respond to `--help` becomes one `error`-level result, so a healthy
/// stack yields an empty `results` array and anything else fails closed.
#[must_use]
pub fn doctor_sarif(rows: &[DoctorRow]) -> serde_json::Value {
    let rules: Vec<_> = STEPS
        .iter()
        .map(|s| {
            serde_json::json!({
                "id": format!("binnacle/{}", s.tool),
                "shortDescription": {
                    "text": format!("Step {}: `{}` engine ({}) is not healthy", s.step, s.tool, s.name)
                },
                "fullDescription": {
                    "text": format!(
                        "binnacle could not find a `{}` binary, or it did not exit successfully for `--help`.",
                        s.tool
                    )
                },
                "help": {
                    "text": format!(
                        "Build or install `{}` so it is discoverable from --root, ~/.cargo/bin, or PATH. `binnacle doctor --build` compiles missing sibling engines.",
                        s.tool
                    )
                },
                "defaultConfiguration": {"level": "error"}
            })
        })
        .collect();

    let results: Vec<_> = rows
        .iter()
        .filter(|r| !r.responds)
        .map(|r| {
            let text = match &r.binary {
                Some(bin) => format!(
                    "Step {}: `{}` was found at {bin} but did not respond to --help",
                    r.step, r.tool
                ),
                None => format!("Step {}: `{}` binary was not found", r.step, r.tool),
            };
            serde_json::json!({
                "ruleId": format!("binnacle/{}", r.tool),
                "level": "error",
                "message": {"text": text},
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": {"uri": SARIF_LOCATION_URI},
                        "region": {"startLine": 1}
                    }
                }]
            })
        })
        .collect();

    serde_json::json!({
        "$schema": SARIF_SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "binnacle",
                    "version": env!("CARGO_PKG_VERSION"),
                    "informationUri": "https://github.com/TechTideOhio/binnacle",
                    "rules": rules
                }
            },
            "results": results
        }]
    })
}

/// Render `doctor` healthcheck rows in JSON, aligned ASCII table, Markdown, or SARIF format.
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
        OutputFormat::Sarif => serde_json::to_string_pretty(&doctor_sarif(rows))
            .map_err(|e| format!("could not serialize SARIF report: {e}")),
    }
}

#[cfg(test)]
mod sarif_tests {
    use super::*;
    use serde_json::Value;

    fn row(step: u8, tool: &'static str, binary: Option<&str>, responds: bool) -> DoctorRow {
        DoctorRow {
            step,
            tool,
            binary: binary.map(str::to_owned),
            responds,
        }
    }

    fn results(doc: &Value) -> &Vec<Value> {
        doc["runs"][0]["results"].as_array().expect("results array")
    }

    #[test]
    fn parse_accepts_sarif_and_error_lists_it() {
        assert_eq!(OutputFormat::parse("sarif"), Ok(OutputFormat::Sarif));
        let err = OutputFormat::parse("xml").expect_err("xml is not a format");
        assert!(err.contains("sarif"), "error should advertise sarif: {err}");
    }

    #[test]
    fn healthy_stack_has_empty_results_and_declares_one_rule_per_engine() {
        let rows: Vec<_> = STEPS
            .iter()
            .map(|s| row(s.step, s.tool, Some("/bin/x"), true))
            .collect();
        let doc = doctor_sarif(&rows);
        assert_eq!(results(&doc).len(), 0);
        let rules = doc["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .expect("rules array");
        assert_eq!(rules.len(), STEPS.len());
    }

    #[test]
    fn document_has_required_top_level_shape() {
        let doc = doctor_sarif(&[]);
        assert_eq!(doc["version"], "2.1.0");
        assert_eq!(doc["$schema"], SARIF_SCHEMA);
        assert_eq!(doc["runs"].as_array().expect("runs").len(), 1);
        assert_eq!(doc["runs"][0]["tool"]["driver"]["name"], "binnacle");
        assert_eq!(
            doc["runs"][0]["tool"]["driver"]["version"],
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn each_unhealthy_engine_is_one_error_result_and_healthy_ones_are_omitted() {
        let rows = [
            row(1, "reval", Some("/opt/reval"), false),
            row(2, "gild", Some("/opt/gild"), true),
            row(6, "keel", None, false),
        ];
        let doc = doctor_sarif(&rows);
        let res = results(&doc);
        assert_eq!(res.len(), 2);
        assert_eq!(res[0]["ruleId"], "binnacle/reval");
        assert_eq!(res[1]["ruleId"], "binnacle/keel");
        for r in res {
            assert_eq!(r["level"], "error");
        }
        let reval_msg = res[0]["message"]["text"].as_str().expect("message");
        assert!(reval_msg.contains("/opt/reval") && reval_msg.contains("did not respond"));
        let keel_msg = res[1]["message"]["text"].as_str().expect("message");
        assert!(keel_msg.contains("keel") && keel_msg.contains("not found"));
    }

    #[test]
    fn every_result_has_a_location_and_references_a_declared_rule() {
        let rows = [row(3, "tessel", None, false), row(4, "assay", None, false)];
        let doc = doctor_sarif(&rows);
        let rule_ids: Vec<&str> = doc["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .expect("rules")
            .iter()
            .map(|r| r["id"].as_str().expect("rule id"))
            .collect();
        for r in results(&doc) {
            let uri = r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"]
                .as_str()
                .expect("location uri");
            assert_ne!(uri, "");
            assert!(rule_ids.contains(&r["ruleId"].as_str().expect("ruleId")));
        }
    }

    #[test]
    fn rules_carry_the_properties_github_requires_and_ids_are_unique() {
        let doc = doctor_sarif(&[]);
        let rules = doc["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .expect("rules");
        let mut seen = std::collections::HashSet::new();
        for r in rules {
            assert!(seen.insert(r["id"].as_str().expect("id").to_owned()));
            for ptr in [
                "/shortDescription/text",
                "/fullDescription/text",
                "/help/text",
            ] {
                let text = r.pointer(ptr).and_then(Value::as_str).unwrap_or("");
                assert!(!text.is_empty(), "rule {} missing {ptr}", r["id"]);
            }
        }
    }

    #[test]
    fn format_doctor_sarif_is_parseable_json() {
        let rows = [row(5, "tide-rill", None, false)];
        let text = format_doctor(&rows, OutputFormat::Sarif).expect("render sarif");
        let doc: Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(doc["runs"][0]["results"][0]["ruleId"], "binnacle/tide-rill");
    }

    #[test]
    fn step_table_refuses_sarif_instead_of_emitting_an_empty_all_clear() {
        let err = format_steps(OutputFormat::Sarif).expect_err("table has no sarif form");
        assert!(err.contains("doctor"));
    }
}
