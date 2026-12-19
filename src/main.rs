use binnacle::{CiProvider, OutputFormat};
use std::{
    env,
    path::{Path, PathBuf},
    process::ExitCode,
};

const USAGE: &str = "usage: binnacle [--root <Tools dir>] [--format <json|table|markdown>] table | doctor [--build] [--format <json|table|markdown>] | run [--quiet|-q] [--pointer </json/pointer>] <tool|step> [args...] | init [--ci github] [--force]";

fn emit<T: serde::Serialize>(v: &T) -> bool {
    match serde_json::to_string_pretty(v) {
        Ok(s) => {
            println!("{s}");
            true
        }
        Err(e) => {
            eprintln!("error: could not serialize output: {e}");
            false
        }
    }
}

fn parse_format_args(
    args: &[String],
    allow_build: bool,
    initial_format: OutputFormat,
    initial_root: &Path,
) -> Result<(OutputFormat, bool, PathBuf), String> {
    let mut format = initial_format;
    let mut build = false;
    let mut root = initial_root.to_path_buf();
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--format" => {
                let Some(raw) = args.get(idx + 1) else {
                    return Err("--format needs a value: json, table, or markdown".to_owned());
                };
                format = OutputFormat::parse(raw)?;
                idx += 2;
            }
            "--root" => {
                let Some(dir) = args.get(idx + 1) else {
                    return Err("--root needs a directory path".to_owned());
                };
                root = PathBuf::from(dir);
                idx += 2;
            }
            "--build" if allow_build => {
                build = true;
                idx += 1;
            }
            other => {
                return Err(format!("unexpected argument '{other}'"));
            }
        }
    }
    Ok((format, build, root))
}

fn cmd_doctor(default_root: &Path, args: &[String], initial_format: OutputFormat) -> ExitCode {
    let (format, build, root) = match parse_format_args(args, true, initial_format, default_root) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    if build {
        if let Err(e) = binnacle::build_missing_tools(&root) {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    }
    let rows = binnacle::doctor(&root);
    let ok = rows.iter().all(|r| r.responds);
    match binnacle::format_doctor(&rows, format) {
        Ok(rendered) => println!("{rendered}"),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn cmd_run(root: &Path, mut rest: &[String]) -> ExitCode {
    let mut pointer = None;
    let mut quiet = false;
    loop {
        match rest.first().map(String::as_str) {
            Some("--quiet" | "-q") => {
                quiet = true;
                rest = &rest[1..];
            }
            Some("--pointer") => {
                let Some(p) = rest.get(1) else {
                    eprintln!("error: --pointer needs a value, e.g. /passed");
                    return ExitCode::from(2);
                };
                pointer = Some(p.clone());
                rest = &rest[2..];
            }
            _ => break,
        }
    }
    let Some((tool, tool_args)) = rest.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match binnacle::run_tool(root, tool, tool_args) {
        Ok(env) => {
            if let Some(p) = pointer {
                match binnacle::extract(&env, &p) {
                    Ok(Some(s)) => {
                        if !quiet {
                            println!("{s}");
                        }
                    }
                    Ok(None) => {
                        eprintln!("error: pointer '{p}' not found in envelope");
                        return ExitCode::from(2);
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
            } else if !quiet && !emit(&env) {
                return ExitCode::from(2);
            }
            if env.passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

fn cmd_init(args: &[String]) -> ExitCode {
    let mut ci = CiProvider::default();
    let mut force = false;
    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--ci" => {
                let Some(raw) = args.get(idx + 1) else {
                    eprintln!("error: --ci needs a value: github");
                    return ExitCode::from(2);
                };
                match CiProvider::parse(raw) {
                    Ok(parsed) => ci = parsed,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
                idx += 2;
            }
            "--force" => {
                force = true;
                idx += 1;
            }
            other => {
                eprintln!("error: unexpected argument '{other}'");
                return ExitCode::from(2);
            }
        }
    }
    match binnacle::init_workflow(Path::new("."), ci, force) {
        Ok(_) => {
            println!("wrote {}", ci.workflow_path().display());
            println!();
            println!("next steps:");
            println!("  1. edit the workflow to install the engines your repository uses and enable their gates");
            println!("  2. check which engines binnacle can find: binnacle doctor --format table");
            println!("  3. commit the workflow and open a pull request to see the gate run");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.len() == 1 && matches!(args[0].as_str(), "--version" | "-V") {
        println!("binnacle {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }

    let mut root = binnacle::detect_root();
    let mut global_format = OutputFormat::Json;
    loop {
        match args.first().map(String::as_str) {
            Some("--root") => {
                if args.len() < 2 {
                    eprintln!("error: --root needs a directory path");
                    return ExitCode::from(2);
                }
                root = PathBuf::from(args.remove(1));
                args.remove(0);
            }
            Some("--format") => {
                let Some(raw) = args.get(1) else {
                    eprintln!("error: --format needs a value: json, table, or markdown");
                    return ExitCode::from(2);
                };
                match OutputFormat::parse(raw) {
                    Ok(fmt) => global_format = fmt,
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
                args.drain(..2);
            }
            _ => break,
        }
    }

    match args.first().map(String::as_str) {
        Some("table") => {
            let (format, _, _) = match parse_format_args(&args[1..], false, global_format, &root) {
                Ok(parsed) => parsed,
                Err(e) => {
                    eprintln!("error: {e}");
                    return ExitCode::from(2);
                }
            };
            match binnacle::format_steps(format) {
                Ok(rendered) => {
                    println!("{rendered}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::from(2)
                }
            }
        }
        Some("doctor") => cmd_doctor(&root, &args[1..], global_format),
        Some("run") => cmd_run(&root, &args[1..]),
        Some("init") => cmd_init(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
