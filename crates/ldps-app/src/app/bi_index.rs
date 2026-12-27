//! The part and set search of LEGO's Building Instructions, done here in
//! memory over the index tex2ldraw writes (`tex2ldraw-cli index`): the same
//! rules as tex2ldraw's own search, in a few milliseconds.

use ldps_core::library::Library;
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub const FORMAT: u64 = 1;

/// Text that may be null.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Mould {
    pub mould: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    /// An element of it, for a picture.
    #[serde(deserialize_with = "text")]
    pub element: String,
    pub elements: u32,
    pub printed: u32,
    pub sets: u32,
    /// The LDraw part it is, if LDraw has it.
    pub ldraw: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Element {
    /// LEGO's element number; a few have none.
    #[serde(deserialize_with = "text")]
    pub element: String,
    #[serde(deserialize_with = "text")]
    pub design: String,
    pub designs: Vec<String>,
    /// The design it is listed under: its first part.
    #[serde(deserialize_with = "text")]
    pub mould: String,
    #[serde(deserialize_with = "text")]
    pub decoration: String,
    pub decorated: bool,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub color: String,
    /// Rebrickable's part number.
    #[serde(deserialize_with = "text")]
    pub part: String,
    /// The sets it is in, and how many there.
    pub sets: BTreeMap<String, u32>,
}

impl Element {
    /// What it is imported by: the element number, or the design without one.
    pub fn key(&self) -> &str {
        if self.element.is_empty() { &self.design } else { &self.element }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Set {
    pub sku: String,
    #[serde(deserialize_with = "text")]
    pub name: String,
    #[serde(deserialize_with = "text")]
    pub theme: String,
    #[serde(deserialize_with = "text")]
    pub year: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct File {
    format: u64,
    made: f64,
    moulds: Vec<Mould>,
    elements: Vec<Element>,
    sets: Vec<Set>,
}

/// What LDraw has of an element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InLdraw {
    /// This part, print and all.
    Yes(String),
    /// Its shape, as this part, but not its print.
    Mould(String),
    No,
}

pub struct BiIndex {
    pub moulds: Vec<Mould>,
    pub elements: Vec<Element>,
    pub sets: Vec<Set>,
    /// When tex2ldraw made it (seconds since 1970).
    pub made: f64,
    /// Per mould: "<mould> <name>", lower case.
    heads: Vec<String>,
    /// Per element: its own numbers and name, lower case.
    words: Vec<String>,
    /// Per element: the numbers and names of the sets it is in, lower case.
    in_sets: Vec<String>,
    /// Per set: "<sku> <name> <theme> <year>", lower case.
    set_heads: Vec<String>,
    mould_at: HashMap<String, usize>,
    set_at: HashMap<String, usize>,
    by_mould: HashMap<String, Vec<u32>>,
    by_set: HashMap<String, Vec<u32>>,
}

/// Whether a searched word is in a thing's own name or number (`head`, any
/// part of it) or in what is known of it (`more`, where a number only counts
/// whole: 3626 finds 3626c and 3626cpr12, not element 4136260 or set 36260).
pub fn term_hit(term: &str, head: &str, more: &str) -> bool {
    head.contains(term) || known_hit(term, more)
}

fn known_hit(term: &str, more: &str) -> bool {
    if !term.bytes().all(|b| b.is_ascii_digit()) {
        return more.contains(term);
    }
    let b = more.as_bytes();
    more.match_indices(term).any(|(i, _)| {
        let before = i > 0 && b[i - 1].is_ascii_digit();
        let after = b.get(i + term.len()).is_some_and(u8::is_ascii_digit);
        !before && !after
    })
}

impl BiIndex {
    pub fn load(path: &Path) -> Result<BiIndex, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Result<BiIndex, String> {
        let File { format, made, mut moulds, mut elements, sets } =
            serde_json::from_str(text).map_err(|e| format!("The search index does not read: {e}. Press Update index."))?;
        if format != FORMAT {
            return Err("The search index is of another version. Press Update index.".into());
        }
        // Pieces of a model that are no part (no number at all) can't be fetched.
        moulds.retain(|m| !m.mould.is_empty());
        elements.retain(|e| !e.key().is_empty());
        let mould_at = moulds.iter().enumerate().map(|(i, m)| (m.mould.clone(), i)).collect();
        let set_at: HashMap<String, usize> = sets.iter().enumerate().map(|(i, s)| (s.sku.clone(), i)).collect();
        let set_names: Vec<String> = sets.iter().map(|s| s.name.to_lowercase()).collect();
        let mut by_mould: HashMap<String, Vec<u32>> = HashMap::new();
        let mut by_set: HashMap<String, Vec<u32>> = HashMap::new();
        let mut words = Vec::with_capacity(elements.len());
        let mut in_sets = Vec::with_capacity(elements.len());
        for (i, e) in elements.iter().enumerate() {
            by_mould.entry(e.mould.clone()).or_default().push(i as u32);
            let own = e.designs.iter().chain([&e.element, &e.decoration, &e.name, &e.color, &e.part]).filter(|x| !x.is_empty());
            words.push(own.map(String::as_str).collect::<Vec<_>>().join("\n").to_lowercase());
            let mut w = String::new();
            for sku in e.sets.keys() {
                by_set.entry(sku.clone()).or_default().push(i as u32);
                w.push_str(sku);
                w.push('\n');
                if let Some(&s) = set_at.get(sku) {
                    w.push_str(&set_names[s]);
                    w.push('\n');
                }
            }
            in_sets.push(w);
        }
        for (sku, v) in &mut by_set {
            v.sort_by_key(|&i| std::cmp::Reverse(elements[i as usize].sets[sku]));
        }
        let heads = moulds.iter().map(|m| format!("{} {}", m.mould, m.name).to_lowercase()).collect();
        let set_heads = sets.iter().map(|s| format!("{} {} {} {}", s.sku, s.name, s.theme, s.year).to_lowercase()).collect();
        Ok(BiIndex { made, moulds, elements, sets, heads, words, in_sets, set_heads, mould_at, set_at, by_mould, by_set })
    }

    pub fn mould(&self, mould: &str) -> Option<&Mould> {
        self.mould_at.get(mould).map(|&i| &self.moulds[i])
    }

    /// A mould's name; for one without, the name of an element of it.
    pub fn mould_name<'a>(&'a self, m: &'a Mould) -> &'a str {
        if !m.name.is_empty() {
            return &m.name;
        }
        let els = self.by_mould.get(&m.mould).into_iter().flatten().map(|&e| &self.elements[e as usize]);
        els.map(|e| e.name.as_str()).find(|n| !n.is_empty()).unwrap_or("No name")
    }

    pub fn set(&self, sku: &str) -> Option<&Set> {
        self.set_at.get(sku).map(|&i| &self.sets[i])
    }

    /// The element of a number.
    pub fn element(&self, number: &str) -> Option<&Element> {
        self.elements.iter().find(|e| !number.is_empty() && e.element == number)
    }

    fn element_hit(&self, terms: &[&str], head: &str, e: u32) -> bool {
        let e = e as usize;
        terms.iter().all(|t| term_hit(t, head, &self.words[e]) || known_hit(t, &self.in_sets[e]))
    }

    /// Designs by number or name, and the ones an element of which has every
    /// word. Moulds LDraw lacks come first; within that, the design itself by
    /// number, then by its own name, then the most printed.
    pub fn search_parts(&self, query: &str) -> Vec<u32> {
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        let mut out = vec![];
        for (i, m) in self.moulds.iter().enumerate() {
            let head = &self.heads[i];
            let own = terms.iter().all(|t| head.contains(t));
            let hit = own || self.by_mould.get(&m.mould).is_some_and(|els| els.iter().any(|&e| self.element_hit(&terms, head, e)));
            if hit {
                let rank = (m.ldraw.is_some(), m.mould != q, !m.mould.starts_with(&q), !own);
                out.push((rank, std::cmp::Reverse((m.printed, m.sets)), i as u32));
            }
        }
        out.sort();
        out.into_iter().map(|t| t.2).collect()
    }

    /// Sets by number, name, theme or year, then the ones with parts that
    /// have the words; the newest first in both.
    pub fn search_sets(&self, query: &str) -> Vec<u32> {
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        // per set, the words found in its parts
        let mut inside = vec![0u32; self.sets.len()];
        for (n, t) in terms.iter().enumerate().take(32) {
            for (e, w) in self.elements.iter().zip(&self.words) {
                if known_hit(t, w) {
                    for sku in e.sets.keys() {
                        if let Some(&s) = self.set_at.get(sku) {
                            inside[s] |= 1 << n;
                        }
                    }
                }
            }
        }
        let mut out = vec![];
        for (i, h) in self.set_heads.iter().enumerate() {
            let own = terms.iter().all(|t| h.contains(t));
            if own || terms.iter().enumerate().take(32).all(|(n, t)| h.contains(t) || inside[i] & (1 << n) != 0) {
                out.push((!own, std::cmp::Reverse((&self.sets[i].year, &self.sets[i].sku)), i as u32));
            }
        }
        out.sort();
        out.into_iter().map(|t| t.2).collect()
    }

    /// The elements (each colour, each print) of a design that have the
    /// words, or all when the words are its own number or name; and how many
    /// it has.
    pub fn mould_elements(&self, mould: &str, query: &str) -> (Vec<u32>, usize) {
        let all = self.by_mould.get(mould).map_or(&[][..], Vec::as_slice);
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        let head = self.mould_at.get(mould).map_or("", |&i| self.heads[i].as_str());
        (all.iter().copied().filter(|&e| self.element_hit(&terms, head, e)).collect(), all.len())
    }

    /// Every element of a set, most used first.
    pub fn set_elements(&self, sku: &str) -> Vec<u32> {
        self.by_set.get(sku).cloned().unwrap_or_default()
    }

    /// The year of the newest set an element is in.
    pub fn newest_year(&self, e: &Element) -> &str {
        e.sets.keys().filter_map(|s| self.set(s)).map(|s| s.year.as_str()).max().unwrap_or("")
    }

    /// What LDraw has of an element: `credits` are the library's parts by the
    /// Rebrickable number their header gives ([`credits`]).
    pub fn in_ldraw(&self, e: &Element, credits: &HashMap<String, String>) -> InLdraw {
        let mould = self.mould(&e.mould).and_then(|m| m.ldraw.clone());
        if e.decorated {
            match (credits.get(&e.part.to_lowercase()), mould) {
                (Some(p), _) => InLdraw::Yes(p.clone()),
                (None, Some(m)) => InLdraw::Mould(m),
                (None, None) => InLdraw::No,
            }
        } else {
            mould.map_or(InLdraw::No, InLdraw::Yes)
        }
    }
}

/// The Rebrickable numbers in a part's header (`0 !KEYWORDS Rebrickable 973pr1234`).
fn rebrickable_numbers(head: &str) -> impl Iterator<Item = String> + '_ {
    head.lines()
        .take_while(|l| matches!(l.trim_start().as_bytes().first(), None | Some(b'0')))
        .filter_map(|l| l.trim_start().strip_prefix("0 !KEYWORDS"))
        .flat_map(|l| l.split(','))
        .filter_map(|k| {
            let (what, number) = k.trim().split_once(char::is_whitespace)?;
            what.eq_ignore_ascii_case("rebrickable").then(|| number.trim().to_lowercase())
        })
}

/// The library's parts by the Rebrickable number they go by: the one in their
/// header, or their own file name. Reads the start of every part.
pub fn credits(lib: &Library) -> HashMap<String, String> {
    let mut parts: Vec<(&str, &Path)> = lib.entries().filter_map(|(k, p)| Some((k.strip_suffix(".dat")?, p))).filter(|(k, _)| !k.contains('/')).collect();
    parts.sort();
    let mut out = HashMap::new();
    for (name, path) in &parts {
        let Ok(start) = ldps_core::files::read_start(path, 4096) else { continue };
        for n in rebrickable_numbers(&String::from_utf8_lossy(&start)) {
            out.entry(n).or_insert_with(|| name.to_string());
        }
    }
    // A file of the number's own name wins.
    out.extend(parts.iter().map(|(n, _)| (n.to_string(), n.to_string())));
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const SAMPLE: &str = r#"{"format":1,"made":0,
      "moulds":[{"mould":"3626","name":"Minifig Head","printed":9,"sets":5,"ldraw":"3626b","element":"1"},
                {"mould":"112021","name":"","printed":1,"sets":1,"ldraw":null,"element":"6528968"}],
      "elements":[{"element":"6528968","design":"112021","designs":["112021"],"mould":"112021","decoration":"1042582","decorated":true,
                   "name":"Minifig Head Special, Simpsons, Krusty the Clown","part":"112021pr0001","color":null,"sets":{"10352":1}},
                  {"element":"4136260","design":"3626","designs":["3626"],"mould":"3626","decoration":"","name":"Minifig Head",
                   "part":"3626c","color":"Yellow","sets":{"36260":2,"10352":1}},
                  {"element":"4500001","design":"3626","designs":["3626"],"mould":"3626","decoration":"77","decorated":true,
                   "name":"Minifig Head with Beard","part":"3626cpr0077","color":"Yellow","sets":{"36260":5}}],
      "sets":[{"sku":"10352","name":"Krusty Burger","theme":"Icons","year":"2025"},{"sku":"36260","name":"Test","theme":"City","year":"2020"}]}"#;

    fn moulds(ix: &BiIndex, q: &str) -> Vec<String> {
        ix.search_parts(q).iter().map(|&i| ix.moulds[i as usize].mould.clone()).collect()
    }

    fn sets(ix: &BiIndex, q: &str) -> Vec<String> {
        ix.search_sets(q).iter().map(|&i| ix.sets[i as usize].sku.clone()).collect()
    }

    #[test]
    fn finds_by_element_words_and_set_names() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        assert_eq!(moulds(&ix, "simpsons"), ["112021"]);
        assert_eq!(moulds(&ix, "simpsons krusty burger"), ["112021"]);
        // the design's own number; moulds LDraw lacks come first in a list
        assert_eq!(moulds(&ix, ""), ["112021", "3626"]);
        assert_eq!(moulds(&ix, "3626"), ["3626"]);
        assert_eq!(moulds(&ix, "nothing"), [""; 0]);
    }

    #[test]
    fn numbers_match_whole_in_what_is_known() {
        assert!(term_hit("3626", "", "3626c\nx"));
        assert!(!term_hit("3626", "", "4136260"));
        assert!(!term_hit("3626", "", "36260"));
        assert!(term_hit("362", "3626 minifig head", ""));
    }

    #[test]
    fn lists_elements_of_moulds_and_sets() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        // the design's own number shows every version, other words narrow them
        assert_eq!(ix.mould_elements("3626", "3626"), (vec![1, 2], 2));
        assert_eq!(ix.mould_elements("3626", "beard"), (vec![2], 2));
        // the most used first
        assert_eq!(ix.set_elements("36260"), [2, 1]);
        assert_eq!(ix.element("6528968").unwrap().mould, "112021");
        assert_eq!(ix.mould_name(&ix.moulds[0]), "Minifig Head");
        assert_eq!(ix.mould_name(&ix.moulds[1]), "Minifig Head Special, Simpsons, Krusty the Clown");
        assert_eq!(ix.newest_year(&ix.elements[1]), "2025");
    }

    #[test]
    fn finds_sets_by_name_theme_year_and_what_is_in_them() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        assert_eq!(sets(&ix, "krusty"), ["10352"]);
        assert_eq!(sets(&ix, "city 2020"), ["36260"]);
        assert_eq!(sets(&ix, "beard"), ["36260"]);
        // the newest first
        assert_eq!(sets(&ix, "minifig head"), ["10352", "36260"]);
        assert_eq!(sets(&ix, ""), ["10352", "36260"]);
    }

    #[test]
    fn pieces_without_a_number_are_left_out() {
        let ix = BiIndex::parse(r#"{"format":1,"moulds":[{"mould":""},{"mould":"1"}],"elements":[{"design":"","sets":{"5":9}},{"design":"1","mould":"1","sets":{"5":1}}],"sets":[{"sku":"5"}]}"#).unwrap();
        assert_eq!((ix.moulds.len(), ix.set_elements("5").len()), (1, 1));
        assert!(BiIndex::parse(r#"{"format":2}"#).is_err());
    }

    #[test]
    fn tells_what_ldraw_has_of_an_element() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        let none = HashMap::new();
        assert_eq!(ix.in_ldraw(&ix.elements[0], &none), InLdraw::No);
        assert_eq!(ix.in_ldraw(&ix.elements[1], &none), InLdraw::Yes("3626b".into()));
        assert_eq!(ix.in_ldraw(&ix.elements[2], &none), InLdraw::Mould("3626b".into()));
        let head = "0 Head\n0 Name: 3626bp77.dat\n0 !KEYWORDS Beard, BrickLink 3626pb77, Rebrickable 3626cpr0077\n\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 x.dat\n0 !KEYWORDS Rebrickable 1\n";
        let found: Vec<String> = rebrickable_numbers(head).collect();
        assert_eq!(found, ["3626cpr0077"]);
        let credits = found.into_iter().map(|n| (n, "3626bp77".to_string())).collect();
        assert_eq!(ix.in_ldraw(&ix.elements[2], &credits), InLdraw::Yes("3626bp77".into()));
    }
}

#[cfg(test)]
mod timing {
    /// LDPS_BI_INDEX=<file> LDRAWDIR=<library> cargo test --release -- --ignored bi_index_timing --nocapture
    #[test]
    #[ignore]
    fn bi_index_timing() {
        let Some(p) = std::env::var_os("LDPS_BI_INDEX") else { return };
        let t = std::time::Instant::now();
        let ix = super::BiIndex::load(std::path::Path::new(&p)).unwrap();
        println!("load {:?}", t.elapsed());
        for q in ["", "simpsons", "minifig head", "3626", "krusty", "tile 2 x 2"] {
            let t = std::time::Instant::now();
            let n = ix.search_parts(q).len();
            let parts = t.elapsed();
            let t = std::time::Instant::now();
            println!("{q:?}: {n} parts in {parts:?}, {} sets in {:?}", ix.search_sets(q).len(), t.elapsed());
        }
        if let Some(lib) = std::env::var_os("LDRAWDIR") {
            let lib = ldps_core::library::Library::open(std::path::Path::new(&lib)).unwrap();
            let t = std::time::Instant::now();
            let c = super::credits(&lib);
            println!("{} numbers of the library in {:?}", c.len(), t.elapsed());
            let have = |e: &&super::Element| e.decorated && matches!(ix.in_ldraw(e, &c), super::InLdraw::Yes(_));
            println!("{} prints LDraw has", ix.elements.iter().filter(have).count());
        }
    }
}
