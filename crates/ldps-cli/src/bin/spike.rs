//! Spike: turn tex2ldraw hand-overs into LDraw parts and measure them against
//! the library's own versions of the same parts.
//!
//! spike part <in_dir> <stem> <out_dir>
//!     reads <stem>.obj / <stem>.json, builds the base mesh (prints stay in tex2ldraw),
//!     renders ours and the official part, writes <stem>.result.json

use ldps_core::colours::Colours;
use ldps_core::geometry::{V3, cross, dot, len, sub};
use ldps_core::import::{ImportOptions, PartInfo, build_part, parse_obj};
use ldps_core::library::{Library, find_library};
use ldps_core::mesh::{Mesh, MeshBuilder, SubfileCache};
use ldps_core::model::{Colour, Document};
use ldps_core::{CheckConfig, Context, Severity, check};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 4 || args[0] != "part" {
        eprintln!("spike part <in_dir> <stem> <out_dir>");
        std::process::exit(2);
    }
    let (inp, stem, out) = (PathBuf::from(&args[1]), args[2].clone(), PathBuf::from(&args[3]));
    match run(&inp, &stem, &out) {
        Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

fn run(inp: &Path, stem: &str, out: &Path) -> Result<Value, String> {
    let rd = |p: PathBuf| std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
    let meta: Value = serde_json::from_str(&rd(inp.join(format!("{stem}.json")))?).map_err(|e| e.to_string())?;
    let lib = Library::open(&find_library().ok_or("no LDraw library")?).map_err(|e| e.to_string())?;
    let colours: Colours = lib.colours.clone();
    std::fs::create_dir_all(out.join("s")).map_err(|e| e.to_string())?;
    let design = meta["design"].as_str().unwrap_or(stem);
    let s = |k: &str| meta[k].as_str().map(str::to_string);
    // where the OBJ sits on the library's part (tex2ldraw's fit), so both share a frame
    let fit = meta.get("ldraw_fit").filter(|f| f.get("R").is_some()).map(|f| {
        let r: Vec<f64> = f["R"].as_array().unwrap().iter().flat_map(|row| row.as_array().unwrap().iter().map(|x| x.as_f64().unwrap())).collect();
        let t: Vec<f64> = f["t"].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect();
        [r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], t[0], t[1], t[2]]
    });

    let (ours, official, stats) = {
        let objs = parse_obj(&rd(inp.join(format!("{stem}.obj")))?);
        let name = format!("bi{design}.dat");
        let info = PartInfo {
            name: name.clone(),
            title: s("name").filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Design {design}")),
            author: "LDraw Part Studio import (spike)".into(),
            extra: vec![format!("0 // From LEGO Building Instructions, design {design}")],
            ..Default::default()
        };
        let opts = ImportOptions { transform: fit, ..ImportOptions::default() };
        let (files, st) = build_part(&objs, &info, &opts);
        for f in &files {
            std::fs::write(out.join(f.name.replace('\\', "/")), &f.text).map_err(|e| e.to_string())?;
        }
        (name, s("ldraw_part"), json!({"triangles_in": st.triangles_in, "triangles": st.triangles, "quads": st.quads,
                                        "edges": st.edges, "conds": st.conds, "studs": st.studs, "colours": st.colours}))
    };

    let mut cache = SubfileCache::default();
    let mut build = |file: &Path| -> Result<Mesh, String> {
        let doc = Document::parse(&std::fs::read_to_string(file).map_err(|e| e.to_string())?);
        let main = Colour::Code(meta_colour(&meta));
        let mut b = MeshBuilder { library: Some(&lib), colours: &colours, base_dir: file.parent(), main_colour: main, cache: &mut cache, open: None, focus: None };
        Ok(b.build(&doc))
    };
    let our_path = out.join(&ours);
    let our_mesh = build(&our_path)?;
    let off_path = official.as_ref().and_then(|o| lib.resolve(&format!("{o}.dat")).map(Path::to_path_buf));
    let off_mesh = match &off_path {
        Some(p) => Some(build(p)?),
        None => None,
    };

    // one camera for both, from the larger of the two
    let bounds = off_mesh.as_ref().and_then(Mesh::bounds).or_else(|| our_mesh.bounds()).ok_or("empty mesh")?;
    let mut images = BTreeMap::new();
    for (view, az) in [("front", 35.0), ("back", 215.0)] {
        let f = format!("{stem}.ours.{view}.png");
        render(&our_mesh, bounds, az, &out.join(&f))?;
        images.insert(format!("ours_{view}"), f);
        if let Some(m) = &off_mesh {
            let f = format!("{stem}.official.{view}.png");
            render(m, bounds, az, &out.join(&f))?;
            images.insert(format!("official_{view}"), f);
        }
    }

    let mut result = json!({
        "stem": stem, "design": design, "name": meta["name"], "ours": ours, "official": official,
        "build": stats, "images": images,
        "files": own_files(out, &ours),
        "checks": checks(out, &ours, &lib),
        "ours_mesh": mesh_stats(&our_mesh),
    });
    if let (Some(m), Some(p)) = (&off_mesh, &off_path) {
        result["official_mesh"] = mesh_stats(m);
        result["official_files"] = library_files(p, &lib);
        result["geometry"] = json!({
            "ours_to_official": distances(&our_mesh.tris.iter().map(|t| t.p).collect::<Vec<_>>(), &m.tris.iter().map(|t| t.p).collect::<Vec<_>>()),
            "official_to_ours": distances(&m.tris.iter().map(|t| t.p).collect::<Vec<_>>(), &our_mesh.tris.iter().map(|t| t.p).collect::<Vec<_>>()),
        });
        result["lines"] = json!({
            "edges_official_covered": coverage(&m.lines.iter().map(|l| l.p).collect::<Vec<_>>(), &our_mesh.lines.iter().map(|l| l.p).collect::<Vec<_>>()),
            "edges_ours_matched": coverage(&our_mesh.lines.iter().map(|l| l.p).collect::<Vec<_>>(), &m.lines.iter().map(|l| l.p).collect::<Vec<_>>()),
            "conds_official_covered": coverage(&m.conds.iter().map(|c| [c.p[0], c.p[1]]).collect::<Vec<_>>(), &our_mesh.conds.iter().map(|c| [c.p[0], c.p[1]]).collect::<Vec<_>>()),
            "conds_ours_matched": coverage(&our_mesh.conds.iter().map(|c| [c.p[0], c.p[1]]).collect::<Vec<_>>(), &m.conds.iter().map(|c| [c.p[0], c.p[1]]).collect::<Vec<_>>()),
        });
    }
    std::fs::write(out.join(format!("{stem}.result.json")), serde_json::to_string_pretty(&result).unwrap()).map_err(|e| e.to_string())?;
    Ok(result)
}

fn meta_colour(meta: &Value) -> u32 {
    meta["regions"]
        .as_array()
        .and_then(|r| r.iter().find(|r| r["obj"] == "Shell"))
        .and_then(|r| r["ldraw_colour"].as_u64())
        .unwrap_or(16) as u32
}

fn mesh_stats(m: &Mesh) -> Value {
    let area: f64 = m.tris.iter().map(|t| len(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0]))) / 2.0).sum();
    json!({"triangles": m.tris.len(), "edges": m.lines.len(), "conds": m.conds.len(), "area": area, "missing": m.missing})
}

/// The file and the subparts next to it that it references (ours).
fn own_files(dir: &Path, name: &str) -> Value {
    let mut out = vec![];
    let mut todo = vec![name.to_string()];
    while let Some(n) = todo.pop() {
        let p = dir.join(n.replace('\\', "/"));
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        out.push(file_summary(&n, &text));
        for l in text.lines().filter(|l| l.starts_with("1 ")) {
            let r = l.split_whitespace().nth(14).unwrap_or("");
            if dir.join(r.replace('\\', "/")).is_file() {
                todo.push(r.to_string());
            }
        }
    }
    json!(out)
}

/// The library file and the subparts (s\ files) it references.
fn library_files(path: &Path, lib: &Library) -> Value {
    let mut out = vec![];
    let mut todo = vec![(path.file_name().unwrap().to_string_lossy().to_string(), path.to_path_buf())];
    while let Some((n, p)) = todo.pop() {
        let Ok(text) = std::fs::read_to_string(&p) else { continue };
        out.push(file_summary(&n, &text));
        for l in text.lines().filter(|l| l.starts_with("1 ")) {
            let r = l.split_whitespace().nth(14).unwrap_or("");
            if r.to_lowercase().starts_with("s\\")
                && let Some(q) = lib.resolve(r)
            {
                todo.push((r.to_string(), q.to_path_buf()));
            }
        }
    }
    json!(out)
}

fn file_summary(name: &str, text: &str) -> Value {
    let count = |k: &str| text.lines().filter(|l| l.trim_start().starts_with(k)).count();
    let mut refs: BTreeMap<String, usize> = BTreeMap::new();
    for l in text.lines().filter(|l| l.starts_with("1 ")) {
        *refs.entry(l.split_whitespace().nth(14).unwrap_or("").to_lowercase()).or_default() += 1;
    }
    json!({"name": name, "bytes": text.len(), "title": text.lines().next().unwrap_or(""), "refs": refs,
           "tris": count("3 "), "quads": count("4 "), "edges": count("2 "), "conds": count("5 ")})
}

fn checks(dir: &Path, name: &str, lib: &Library) -> Value {
    let mut by: HashMap<String, usize> = HashMap::new();
    let (mut errors, mut warnings) = (0, 0);
    let files = own_files(dir, name);
    for f in files.as_array().unwrap() {
        let n = f["name"].as_str().unwrap();
        let p = dir.join(n.replace('\\', "/"));
        let doc = Document::parse(&std::fs::read_to_string(&p).unwrap_or_default());
        let ctx = Context { file_name: Some(n), base_dir: Some(dir), library: Some(lib), open: &[] };
        for i in check(&doc, &ctx, &CheckConfig::default()) {
            match i.severity {
                Severity::Error => errors += 1,
                Severity::Warning => warnings += 1,
                _ => {}
            }
            *by.entry(i.code.to_string()).or_default() += 1;
        }
    }
    json!({"errors": errors, "warnings": warnings, "by_code": by})
}

// ------------------------------------------------------------ geometry

fn closest_on_tri(p: V3, t: &[V3; 3]) -> V3 {
    // Ericson, Real-Time Collision Detection 5.1.5
    let (a, b, c) = (t[0], t[1], t[2]);
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return [b[0] + w * (c[0] - b[0]), b[1] + w * (c[1] - b[1]), b[2] + w * (c[2] - b[2])];
    }
    let denom = 1.0 / (va + vb + vc);
    let (v, w) = (vb * denom, vc * denom);
    [a[0] + ab[0] * v + ac[0] * w, a[1] + ab[1] * v + ac[1] * w, a[2] + ab[2] * v + ac[2] * w]
}

/// Triangles in a grid of cubes, for nearest-point queries.
struct Grid<'a> {
    tris: &'a [[V3; 3]],
    cell: f64,
    cells: HashMap<[i64; 3], Vec<usize>>,
}

impl<'a> Grid<'a> {
    fn new(tris: &'a [[V3; 3]], cell: f64) -> Self {
        let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        for (i, t) in tris.iter().enumerate() {
            let lo: Vec<i64> = (0..3).map(|k| (t.iter().map(|p| p[k]).fold(f64::MAX, f64::min) / cell).floor() as i64).collect();
            let hi: Vec<i64> = (0..3).map(|k| (t.iter().map(|p| p[k]).fold(f64::MIN, f64::max) / cell).floor() as i64).collect();
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        cells.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        Grid { tris, cell, cells }
    }

    fn nearest(&self, p: V3, cap: f64) -> f64 {
        let c = p.map(|v| (v / self.cell).floor() as i64);
        let mut best = f64::MAX;
        let rings = (cap / self.cell).ceil() as i64 + 1;
        for r in 0..=rings {
            for x in -r..=r {
                for y in -r..=r {
                    for z in -r..=r {
                        if x.abs().max(y.abs()).max(z.abs()) != r {
                            continue;
                        }
                        if let Some(list) = self.cells.get(&[c[0] + x, c[1] + y, c[2] + z]) {
                            for &i in list {
                                best = best.min(len(sub(closest_on_tri(p, &self.tris[i]), p)));
                            }
                        }
                    }
                }
            }
            if best <= r as f64 * self.cell {
                break;
            }
        }
        best.min(cap)
    }
}

/// Points spread over `from` by area, and how far each is from `to` (LDU).
fn distances(from: &[[V3; 3]], to: &[[V3; 3]]) -> Value {
    if from.is_empty() || to.is_empty() {
        return Value::Null;
    }
    let grid = Grid::new(to, 2.0);
    let areas: Vec<f64> = from.iter().map(|t| len(cross(sub(t[1], t[0]), sub(t[2], t[0]))) / 2.0).collect();
    let total: f64 = areas.iter().sum();
    let n = 30000.0;
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut d = vec![];
    let mut weights = vec![];
    for (t, a) in from.iter().zip(&areas) {
        let k = ((a / total) * n).ceil().max(1.0) as usize;
        for _ in 0..k {
            let (mut u, mut v) = (rnd(), rnd());
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let p = [0, 1, 2].map(|i| t[0][i] + u * (t[1][i] - t[0][i]) + v * (t[2][i] - t[0][i]));
            d.push(grid.nearest(p, 20.0));
            weights.push(a / k as f64);
        }
    }
    let w: f64 = weights.iter().sum();
    let mean = d.iter().zip(&weights).map(|(d, w)| d * w).sum::<f64>() / w;
    let within = |lim: f64| d.iter().zip(&weights).filter(|(d, _)| **d <= lim).map(|(_, w)| w).sum::<f64>() / w;
    let mut s = d.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |f: f64| s[((s.len() - 1) as f64 * f) as usize];
    json!({"mean": mean, "p95": q(0.95), "max": q(1.0), "within_0_1": within(0.1), "within_0_5": within(0.5), "within_2": within(2.0)})
}

/// Share of the length of `lines` that lies within 0.5 LDU of one of `of`.
fn coverage(lines: &[[V3; 2]], of: &[[V3; 2]]) -> Value {
    if lines.is_empty() {
        return Value::Null;
    }
    // segments as flat triangles, so the same grid finds the nearest one
    let tris: Vec<[V3; 3]> = of.iter().map(|s| [s[0], s[1], s[1]]).collect();
    let grid = Grid::new(&tris, 2.0);
    let (mut total, mut hit) = (0.0, 0.0);
    for s in lines {
        let l = len(sub(s[1], s[0]));
        let k = (l / 0.5).ceil().max(1.0) as usize;
        for i in 0..k {
            let f = (i as f64 + 0.5) / k as f64;
            let p = [0, 1, 2].map(|j| s[0][j] + f * (s[1][j] - s[0][j]));
            total += l / k as f64;
            if !tris.is_empty() && grid.nearest(p, 1.0) <= 0.5 {
                hit += l / k as f64;
            }
        }
    }
    json!({"share": hit / total, "length": total, "count": lines.len()})
}

// ------------------------------------------------------------ render

const W: usize = 560;
const H: usize = 560;

fn norm(a: V3) -> V3 {
    let l = len(a).max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}

/// Software render: flat-shaded faces, edge lines and the conditional lines
/// whose controls lie on one side, seen from `az` degrees round, 30 above.
fn render(m: &Mesh, bounds: ([f64; 3], [f64; 3]), az: f64, path: &Path) -> Result<(), String> {
    let (lo, hi) = bounds;
    let c = [0, 1, 2].map(|k| (lo[k] + hi[k]) / 2.0);
    let radius = len(sub(hi, lo)) / 2.0;
    let (a, el) = (az.to_radians(), 30f64.to_radians());
    // eye direction in LDraw axes (Y down, front is -Z)
    let e = [el.cos() * a.sin(), -el.sin(), -el.cos() * a.cos()];
    let f = [-e[0], -e[1], -e[2]];
    let r = norm(cross(f, [0.0, -1.0, 0.0]));
    let u = cross(r, f);
    let scale = (W.min(H) as f64 * 0.46) / radius.max(1e-6);
    let proj = |p: V3| {
        let q = sub(p, c);
        (W as f64 / 2.0 + dot(q, r) * scale, H as f64 / 2.0 - dot(q, u) * scale, dot(q, f))
    };
    let mut img = vec![[246u8, 246, 244]; W * H];
    let mut z = vec![f64::MAX; W * H];
    let light = norm([0.3 * r[0] + 0.6 * u[0] - f[0], 0.3 * r[1] + 0.6 * u[1] - f[1], 0.3 * r[2] + 0.6 * u[2] - f[2]]);
    for t in &m.tris {
        let n = norm(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
        let shade = 0.45 + 0.55 * dot(n, light).abs();
        let col = [0, 1, 2].map(|k| (t.colour[k] as f64 * shade).min(255.0) as u8);
        let v = t.p.map(proj);
        let (x0, x1) = (v.iter().map(|p| p.0).fold(f64::MAX, f64::min).floor().max(0.0) as usize, v.iter().map(|p| p.0).fold(f64::MIN, f64::max).ceil().min(W as f64 - 1.0) as usize);
        let (y0, y1) = (v.iter().map(|p| p.1).fold(f64::MAX, f64::min).floor().max(0.0) as usize, v.iter().map(|p| p.1).fold(f64::MIN, f64::max).ceil().min(H as f64 - 1.0) as usize);
        let area = (v[1].0 - v[0].0) * (v[2].1 - v[0].1) - (v[2].0 - v[0].0) * (v[1].1 - v[0].1);
        if area.abs() < 1e-9 || x0 > x1 || y0 > y1 {
            continue;
        }
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let w0 = ((v[1].0 - px) * (v[2].1 - py) - (v[2].0 - px) * (v[1].1 - py)) / area;
                let w1 = ((v[2].0 - px) * (v[0].1 - py) - (v[0].0 - px) * (v[2].1 - py)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let d = w0 * v[0].2 + w1 * v[1].2 + w2 * v[2].2;
                let i = y * W + x;
                if d < z[i] {
                    z[i] = d;
                    img[i] = col;
                }
            }
        }
    }
    let mut line = |a: V3, b: V3, col: [u8; 3]| {
        let (pa, pb) = (proj(a), proj(b));
        let steps = ((pb.0 - pa.0).abs().max((pb.1 - pa.1).abs()).ceil() as usize).max(1);
        for s in 0..=steps {
            let f = s as f64 / steps as f64;
            let (x, y, d) = (pa.0 + f * (pb.0 - pa.0), pa.1 + f * (pb.1 - pa.1), pa.2 + f * (pb.2 - pa.2));
            if x < 0.0 || y < 0.0 || x >= W as f64 || y >= H as f64 {
                continue;
            }
            let i = y as usize * W + x as usize;
            if d <= z[i] + 0.6 / scale.min(1.0) + 0.6 {
                img[i] = col;
            }
        }
    };
    for l in &m.lines {
        line(l.p[0], l.p[1], [30, 30, 30]);
    }
    for cnd in &m.conds {
        let (a, b, c1, c2) = (proj(cnd.p[0]), proj(cnd.p[1]), proj(cnd.p[2]), proj(cnd.p[3]));
        let side = |p: (f64, f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
        if side(c1) * side(c2) > 0.0 {
            line(cnd.p[0], cnd.p[1], [30, 30, 30]);
        }
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), W as u32, H as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| e.to_string())?;
    w.write_image_data(&img.concat()).map_err(|e| e.to_string())?;
    Ok(())
}
