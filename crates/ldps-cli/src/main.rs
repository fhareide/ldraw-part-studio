//! `ldps`: check, round and fix LDraw files from the command line.

use clap::{Args, Parser, Subcommand, ValueEnum};
use ldps_core::check::apply_fixes;
use ldps_core::library::{find_library, ldraw_files};
use ldps_core::round::round_document;
use ldps_core::{CheckConfig, Context, Document, Issue, Library, Precision, Severity, check};
use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "ldps", version, about = "LDraw Part Studio: check, round and fix LDraw files")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Args, Clone)]
struct LibArgs {
    /// LDraw library folder (default: $LDRAWDIR or a standard location)
    #[arg(long, global = true)]
    library: Option<PathBuf>,
    /// Do not use a library (no missing-file or colour checks)
    #[arg(long, global = true)]
    no_library: bool,
}

#[derive(Args, Clone, Copy)]
struct PrecisionArgs {
    /// Decimals kept for coordinates
    #[arg(long, default_value_t = Precision::default().coords)]
    coords: u32,
    /// Decimals kept for matrix values
    #[arg(long, default_value_t = Precision::default().matrix)]
    matrix: u32,
}

impl PrecisionArgs {
    fn get(self) -> Precision {
        Precision { coords: self.coords, matrix: self.matrix }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Level {
    Info,
    Warning,
    Error,
}

impl From<Level> for Severity {
    fn from(l: Level) -> Severity {
        match l {
            Level::Info => Severity::Info,
            Level::Warning => Severity::Warning,
            Level::Error => Severity::Error,
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// Check files or folders and list problems
    Check {
        paths: Vec<PathBuf>,
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Lowest severity to show
        #[arg(long, value_enum, default_value = "warning")]
        min: Level,
        /// Print JSON instead of text
        #[arg(long)]
        json: bool,
    },
    /// Round coordinates and matrices
    Round {
        file: PathBuf,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Write the result back to the file (otherwise print the changed lines)
        #[arg(long)]
        write: bool,
    },
    /// Apply the automatic fixes
    Fix {
        file: PathBuf,
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Only fix these issue codes (repeatable); default: all with a fix
        #[arg(long = "code")]
        codes: Vec<String>,
        /// Write the result back to the file (otherwise print it)
        #[arg(long)]
        write: bool,
    },
    /// Check a whole library and summarise: speed, round-trip, issues by code
    Scan {
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Write every issue as JSON to this file
        #[arg(long)]
        json_out: Option<PathBuf>,
        /// Example files to list per issue code
        #[arg(long, default_value_t = 3)]
        examples: usize,
    },
}

fn open_library(args: &LibArgs) -> Result<Option<Library>, String> {
    if args.no_library {
        return Ok(None);
    }
    let Some(root) = args.library.clone().or_else(find_library) else {
        eprintln!("note: no LDraw library found; use --library to enable missing-file and colour checks");
        return Ok(None);
    };
    Library::open(&root).map(Some).map_err(|e| e.to_string())
}

fn read_doc(path: &Path) -> Result<Document, String> {
    std::fs::read(path)
        .map(|b| Document::from_bytes(&b))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn check_file(path: &Path, lib: Option<&Library>, cfg: &CheckConfig) -> Result<(Document, Vec<Issue>), String> {
    let doc = read_doc(path)?;
    let name = path.to_string_lossy();
    let ctx = Context { file_name: Some(&name), base_dir: path.parent(), library: lib };
    let issues = check(&doc, &ctx, cfg);
    Ok((doc, issues))
}

fn expand(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = vec![];
    for p in paths {
        if p.is_dir() {
            out.extend(ldraw_files(p));
        } else {
            out.push(p.clone());
        }
    }
    out
}

fn sev_word(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "info",
    }
}

fn print_issue(path: &Path, i: &Issue) {
    let loc = i.line.map(|l| format!(":{}", l + 1)).unwrap_or_default();
    let fix = if i.fix.is_some() { " [fixable]" } else { "" };
    println!("{}{loc}: {}[{}] {}{fix}", path.display(), sev_word(i.severity), i.code, i.message);
}

fn write_text(path: &Path, doc: &Document) -> Result<(), String> {
    std::fs::write(path, doc.to_text()).map_err(|e| format!("{}: {e}", path.display()))
}

fn run(cli: Cli) -> Result<ExitCode, String> {
    match cli.cmd {
        Cmd::Check { paths, lib, precision, min, json } => {
            if paths.is_empty() {
                return Err("give one or more files or folders".into());
            }
            let library = open_library(&lib)?;
            let cfg = CheckConfig { precision: precision.get(), ..Default::default() };
            let min: Severity = min.into();
            let files = expand(&paths);
            let results: Vec<(PathBuf, Result<Vec<Issue>, String>)> = files
                .par_iter()
                .map(|p| (p.clone(), check_file(p, library.as_ref(), &cfg).map(|(_, i)| i)))
                .collect();
            let mut errors = 0;
            let mut report = vec![];
            for (path, r) in &results {
                match r {
                    Err(e) => {
                        eprintln!("{e}");
                        errors += 1;
                    }
                    Ok(issues) => {
                        let shown: Vec<&Issue> = issues.iter().filter(|i| i.severity >= min).collect();
                        errors += issues.iter().filter(|i| i.severity == Severity::Error).count();
                        if json {
                            report.push(serde_json::json!({ "file": path, "issues": shown }));
                        } else {
                            shown.iter().for_each(|i| print_issue(path, i));
                        }
                    }
                }
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                eprintln!("{} file(s) checked, {errors} error(s)", files.len());
            }
            Ok(if errors > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS })
        }
        Cmd::Round { file, precision, write } => {
            let mut doc = read_doc(&file)?;
            let edits = round_document(&doc, precision.get());
            if write {
                doc.apply(&edits);
                write_text(&file, &doc)?;
                eprintln!("{} line(s) rounded", edits.len());
            } else {
                for e in &edits {
                    println!("{}:{}: {}", file.display(), e.line + 1, e.insert[0]);
                }
                eprintln!("{} line(s) would change; use --write to save", edits.len());
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Fix { file, lib, precision, codes, write } => {
            let library = open_library(&lib)?;
            let cfg = CheckConfig { precision: precision.get(), ..Default::default() };
            let mut doc = read_doc(&file)?;
            let name = file.to_string_lossy();
            let ctx = Context { file_name: Some(&name), base_dir: file.parent(), library: library.as_ref() };
            let mut total = 0;
            // Fixes can expose new issues (a split quad may need rounding), so repeat.
            for _ in 0..5 {
                let issues = check(&doc, &ctx, &cfg);
                let n = apply_fixes(&mut doc, &issues, |i| codes.is_empty() || codes.iter().any(|c| c == i.code));
                total += n;
                if n == 0 {
                    break;
                }
            }
            if write {
                write_text(&file, &doc)?;
            } else {
                print!("{}", doc.to_text());
            }
            eprintln!("{total} fix(es) applied");
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Scan { lib, precision, json_out, examples } => {
            let t0 = Instant::now();
            let library = open_library(&lib)?.ok_or("scan needs a library (use --library)")?;
            let files = library.official_files();
            let t_index = t0.elapsed();
            let cfg = CheckConfig { precision: precision.get(), ..Default::default() };
            let t1 = Instant::now();
            let results: Vec<(PathBuf, Result<(bool, Vec<Issue>, usize), String>)> = files
                .par_iter()
                .map(|p| {
                    let r = std::fs::read(p).map_err(|e| e.to_string()).and_then(|bytes| {
                        let lines = bytecount_lines(&bytes);
                        let name = p.to_string_lossy();
                        let doc = Document::from_bytes(&bytes);
                        let ctx = Context { file_name: Some(&name), base_dir: p.parent(), library: Some(&library) };
                        let issues = check(&doc, &ctx, &cfg);
                        // Round-trip: writing back must give the same bytes
                        // (except for BOMs, mixed endings and non-UTF-8 files).
                        let exact = doc.had_bom || doc.mixed_eol || doc.not_utf8 || doc.to_text().as_bytes() == bytes.as_slice();
                        Ok((exact, issues, lines))
                    });
                    (p.clone(), r)
                })
                .collect();
            let t_check = t1.elapsed();

            let mut by_code: BTreeMap<(Severity, &str), (usize, Vec<String>)> = BTreeMap::new();
            let mut files_with: BTreeMap<(Severity, &str), usize> = BTreeMap::new();
            let mut roundtrip_fail = vec![];
            let mut read_fail = 0;
            let mut total_lines = 0;
            for (path, r) in &results {
                let Ok((exact, issues, lines)) = r else {
                    read_fail += 1;
                    continue;
                };
                total_lines += lines;
                if !exact {
                    roundtrip_fail.push(path);
                }
                let mut codes_here = std::collections::BTreeSet::new();
                for i in issues {
                    let e = by_code.entry((i.severity, i.code)).or_default();
                    e.0 += 1;
                    if codes_here.insert((i.severity, i.code)) && e.1.len() < examples {
                        let loc = i.line.map(|l| format!(":{}", l + 1)).unwrap_or_default();
                        let rel = path.strip_prefix(&library.root).unwrap_or(path);
                        e.1.push(format!("{}{loc}  {}", rel.display(), i.message));
                    }
                }
                for c in codes_here {
                    *files_with.entry(c).or_default() += 1;
                }
            }

            println!("Library: {}", library.root.display());
            println!(
                "{} files, {} lines; index {:.2?}, parse+check {:.2?} ({:.0} files/s)",
                files.len(),
                total_lines,
                t_index,
                t_check,
                files.len() as f64 / t_check.as_secs_f64()
            );
            println!("Colours in LDConfig: {}", library.colours.len());
            println!("Read failures: {read_fail}");
            println!("Round-trip failures: {}", roundtrip_fail.len());
            for p in roundtrip_fail.iter().take(examples) {
                println!("    {}", p.display());
            }
            println!();
            println!("{:<9} {:<24} {:>9} {:>7}", "severity", "code", "issues", "files");
            for (sev, code) in by_code.keys().rev() {
                let (n, ex) = &by_code[&(*sev, *code)];
                println!("{:<9} {:<24} {:>9} {:>7}", sev_word(*sev), code, n, files_with[&(*sev, *code)]);
                for e in ex {
                    println!("              {e}");
                }
            }
            if let Some(out) = json_out {
                let all: Vec<_> = results
                    .iter()
                    .filter_map(|(p, r)| r.as_ref().ok().map(|(_, i, _)| serde_json::json!({ "file": p, "issues": i })))
                    .collect();
                std::fs::write(&out, serde_json::to_string(&all).unwrap()).map_err(|e| e.to_string())?;
                println!("\nWrote {}", out.display());
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

fn bytecount_lines(b: &[u8]) -> usize {
    b.iter().filter(|&&c| c == b'\n').count()
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
