//! `ldps`: check, round and fix LDraw files from the command line.

use clap::{Args, Parser, Subcommand, ValueEnum};
use ldps_core::check::apply_fixes;
use ldps_core::files;
use ldps_core::library::{find_library, ldraw_files, library_root};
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
    /// LDraw library, a folder or complete.zip (default: $LDRAWDIR or a standard location)
    #[arg(long, global = true)]
    library: Option<PathBuf>,
    /// Another library after it, a folder or a zip (give it again for more)
    #[arg(long, global = true)]
    extra_library: Vec<PathBuf>,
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

#[derive(Clone, Copy, ValueEnum)]
enum ToolName {
    /// Add missing edge and conditional lines
    Edger,
    /// Add the conditional lines a minifig head (3626, 28621) lacks
    HeadLines,
    /// Merge near-identical vertices
    Unify,
    /// Join flat triangle pairs into quads
    Rectify,
    /// Split geometry along an axis plane (--plane)
    Slice,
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
        /// Also warn about T-junctions just off an edge (the file's own faces only)
        #[arg(long)]
        tjunctions: bool,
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
    /// Apply the automatic fixes to files or folders
    Fix {
        paths: Vec<PathBuf>,
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Only fix these issue codes (repeatable); default: all with a fix
        #[arg(long = "code")]
        codes: Vec<String>,
        /// Only fix the header (codes starting with "header")
        #[arg(long)]
        header: bool,
        /// Write the results back to the files (otherwise print one file, or
        /// list what would change in several)
        #[arg(long)]
        write: bool,
    },
    /// Run a geometry tool on a whole file
    Tool {
        #[arg(value_enum)]
        tool: ToolName,
        file: PathBuf,
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// Edger: fold angle (degrees) from which edges are hard lines
        #[arg(long, default_value_t = 50.0)]
        hard: f64,
        /// Edger: do not add lines along open boundaries
        #[arg(long)]
        no_boundary: bool,
        /// Edger: vertices closer than this (LDU) are the same one
        #[arg(long, default_value_t = ldps_core::tools::MATCH_DIST)]
        match_distance: f64,
        /// Edger: edge lines on the open edges of subfiles too
        #[arg(long)]
        subfile_boundary: bool,
        /// Unify: merge vertices closer than this (LDU)
        #[arg(long, default_value_t = 0.001)]
        tolerance: f64,
        /// Slice: the plane, as x=VALUE, y=VALUE or z=VALUE
        #[arg(long)]
        plane: Option<String>,
        /// Write the result back to the file (otherwise print it)
        #[arg(long)]
        write: bool,
    },
    /// Find plain geometry that library primitives draw, and replace it
    Prims {
        file: PathBuf,
        #[command(flatten)]
        lib: LibArgs,
        #[command(flatten)]
        precision: PrecisionArgs,
        /// How far (LDU) the geometry may be from the primitive
        #[arg(long, default_value_t = 0.05)]
        tolerance: f64,
        /// Leave out circles whose segment count has no primitive
        #[arg(long)]
        no_odd: bool,
        /// Do not look for studs
        #[arg(long)]
        no_studs: bool,
        /// Replace the finds that keep the shape and write the file back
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
    for o in &args.extra_library {
        library_root(o, false).map_err(|e| e.to_string())?;
    }
    Library::open_with(&root, &args.extra_library).map(Some).map_err(|e| e.to_string())
}

fn read_doc(path: &Path) -> Result<Document, String> {
    files::read(path).map(|b| Document::from_bytes(&b)).map_err(|e| format!("{}: {e}", path.display()))
}

fn check_file(path: &Path, lib: Option<&Library>, cfg: &CheckConfig) -> Result<(Document, Vec<Issue>), String> {
    let doc = read_doc(path)?;
    let name = path.to_string_lossy();
    let ctx = Context { file_name: Some(&name), base_dir: path.parent(), library: lib, open: &[] };
    let mut issues = check(&doc, &ctx, cfg);
    if cfg.tjunctions {
        issues.extend(ldps_core::tjunction::issues(&doc, Default::default(), cfg.precision.coords));
    }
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
        Cmd::Check { paths, lib, precision, min, json, tjunctions } => {
            if paths.is_empty() {
                return Err("give one or more files or folders".into());
            }
            let library = open_library(&lib)?;
            let cfg = CheckConfig { precision: precision.get(), tjunctions, ..Default::default() };
            let min: Severity = min.into();
            let files = expand(&paths);
            let results: Vec<(PathBuf, Result<Vec<Issue>, String>)> =
                files.par_iter().map(|p| (p.clone(), check_file(p, library.as_ref(), &cfg).map(|(_, i)| i))).collect();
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
        Cmd::Fix { paths, lib, precision, codes, header, write } => {
            let library = open_library(&lib)?;
            let cfg = CheckConfig { precision: precision.get(), ..Default::default() };
            let files = expand(&paths);
            let wanted = |code: &str| (codes.is_empty() || codes.iter().any(|c| c == code)) && (!header || code.starts_with("header"));
            let (mut total, mut changed) = (0, 0);
            for file in &files {
                let mut doc = read_doc(file)?;
                let name = file.to_string_lossy();
                let ctx = Context { file_name: Some(&name), base_dir: file.parent(), library: library.as_ref(), open: &[] };
                let mut n_file = 0;
                // Fixes can expose new issues (a split quad may need rounding), so repeat.
                for _ in 0..5 {
                    let issues = check(&doc, &ctx, &cfg);
                    let n = apply_fixes(&mut doc, &issues, |i| wanted(i.code));
                    n_file += n;
                    if n == 0 {
                        break;
                    }
                }
                total += n_file;
                if n_file > 0 {
                    changed += 1;
                }
                if write {
                    if n_file > 0 {
                        write_text(file, &doc)?;
                    }
                } else if files.len() == 1 {
                    print!("{}", doc.to_text());
                } else if n_file > 0 {
                    println!("{}: {n_file} fix(es)", file.display());
                }
            }
            eprintln!(
                "{total} fix(es) in {changed} of {} file(s){}",
                files.len(),
                if write || files.len() == 1 { "" } else { " (not written: add --write)" }
            );
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Prims { file, lib, precision, tolerance, no_odd, no_studs, write } => {
            use ldps_core::primfind;
            let library = open_library(&lib)?.ok_or("finding primitives needs a library")?;
            let mut doc = read_doc(&file)?;
            let load = |n: &str| library.resolve(n).and_then(|p| files::read(p).ok()).map(|b| std::sync::Arc::new(Document::from_bytes(&b)));
            let opts = primfind::FindOptions { tolerance, odd_counts: !no_odd, studs: !no_studs };
            let t0 = Instant::now();
            let finds = primfind::find(&doc, None, opts, &load);
            let took = t0.elapsed();
            for f in &finds {
                let flags = if f.changes_shape { "  [changes shape]" } else { "" };
                println!(
                    "line {:>5}  {:<40} {:>4} lines  off {:.4}{}  {}",
                    f.removes[0] + 1,
                    f.label,
                    f.removes.len(),
                    f.deviation,
                    flags,
                    f.files.join(" + ")
                );
                for n in &f.notes {
                    println!("             {n}");
                }
            }
            let replaced: usize = finds.iter().map(|f| f.removes.len()).sum();
            eprintln!("{} finds replacing {replaced} lines, in {:.0?}", finds.len(), took);
            if write {
                let keep: Vec<&primfind::Find> = finds.iter().filter(|f| !f.changes_shape).collect();
                doc.apply(&primfind::apply(&keep, precision.get()));
                std::fs::write(&file, doc.to_text()).map_err(|e| e.to_string())?;
                eprintln!("wrote {} ({} finds applied)", file.display(), keep.len());
            }
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Tool { tool, file, lib, precision, hard, no_boundary, match_distance, subfile_boundary, tolerance, plane, write } => {
            use ldps_core::tools;
            let mut doc = read_doc(&file)?;
            let p = precision.get();
            let t0 = Instant::now();
            let result = match tool {
                ToolName::Edger | ToolName::HeadLines | ToolName::Unify => {
                    // Edges inside referenced primitives already exist.
                    let library = open_library(&lib)?;
                    let colours = library.as_ref().map(|l| l.colours.clone()).unwrap_or_default();
                    let mut cache = ldps_core::mesh::SubfileCache::default();
                    let mesh = ldps_core::mesh::MeshBuilder {
                        library: library.as_ref(),
                        colours: &colours,
                        base_dir: file.parent(),
                        main_colour: ldps_core::model::Colour::Code(16),
                        cache: &mut cache,
                        open: None,
                        focus: None,
                    }
                    .build(&doc);
                    let (lines, conds, faces, owners) = surroundings(&doc, &mesh);
                    let around = tools::Surroundings { lines: &lines, conds: &conds, faces: &faces, owners: &owners };
                    if matches!(tool, ToolName::Unify) {
                        let fixed: Vec<_> = faces.iter().flatten().chain(lines.iter().flatten()).copied().collect();
                        tools::unify(&doc, None, &fixed, tolerance, p)
                    } else if matches!(tool, ToolName::HeadLines) {
                        ldps_core::head::head_lines(&doc, None, around, p)
                    } else {
                        let head = ldps_core::head::is_head_name(&file.to_string_lossy()) || ldps_core::head::is_head_shape(&doc);
                        let opts = tools::EdgerOptions { hard_deg: hard, boundary: !no_boundary, head, match_dist: match_distance, sub_boundary: subfile_boundary, ..Default::default() };
                        tools::edger(&doc, None, around, opts, p)
                    }
                }
                ToolName::Rectify => tools::rectify(&doc, None, Default::default()),
                ToolName::Slice => {
                    let spec = plane.ok_or("slice needs --plane, for example --plane x=10")?;
                    let (axis, value) = spec.split_once('=').ok_or("--plane looks like x=10")?;
                    let axis = match axis.trim().to_ascii_lowercase().as_str() {
                        "x" => 0,
                        "y" => 1,
                        "z" => 2,
                        _ => return Err("--plane axis must be x, y or z".into()),
                    };
                    let value: f64 = value.trim().parse().map_err(|_| "--plane value must be a number")?;
                    tools::slice(&doc, None, tools::Plane::axis(axis, value), p)
                }
            };
            let took = t0.elapsed();
            doc.apply(&result.edits);
            if write {
                write_text(&file, &doc)?;
            } else {
                print!("{}", doc.to_text());
            }
            eprintln!("{} ({took:.2?})", result.summary);
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Scan { lib, precision, json_out, examples } => {
            let t0 = Instant::now();
            let library = open_library(&lib)?.ok_or("scan needs a library (use --library)")?;
            let files = library.official_files();
            let t_index = t0.elapsed();
            let cfg = CheckConfig { precision: precision.get(), ..Default::default() };
            let t1 = Instant::now();
            type Checked = Result<(bool, Vec<Issue>, usize), String>;
            let results: Vec<(PathBuf, Checked)> = files
                .par_iter()
                .map(|p| {
                    let r = files::read(p).map_err(|e| e.to_string()).map(|bytes| {
                        let lines = bytecount_lines(&bytes);
                        let name = p.to_string_lossy();
                        let doc = Document::from_bytes(&bytes);
                        let ctx = Context { file_name: Some(&name), base_dir: p.parent(), library: Some(&library), open: &[] };
                        let issues = check(&doc, &ctx, &cfg);
                        // Round-trip: writing back must give the same bytes
                        // (except for BOMs, mixed endings and non-UTF-8 files).
                        let exact = doc.had_bom || doc.mixed_eol || doc.not_utf8 || doc.to_text().as_bytes() == bytes.as_slice();
                        (exact, issues, lines)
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

/// What referenced subfiles draw: their lines and faces, for the edger.
#[allow(clippy::type_complexity)]
fn surroundings(doc: &Document, mesh: &ldps_core::mesh::Mesh) -> (ldps_core::tools::Segments, ldps_core::tools::CondLines, ldps_core::tools::Triangles, Vec<u32>) {
    let from_ref = |s: u32| matches!(doc.lines.get(s as usize).map(|l| &l.kind), Some(ldps_core::Kind::Ref(_)));
    let lines = mesh.lines.iter().filter(|l| from_ref(l.source)).map(|l| l.p).collect();
    let conds = mesh.conds.iter().filter(|c| from_ref(c.source)).map(|c| c.p).collect();
    let (faces, owners) = mesh.tris.iter().filter(|t| from_ref(t.source)).map(|t| (t.p, t.source)).unzip();
    (lines, conds, faces, owners)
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
