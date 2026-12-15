//! The part and set search of LEGO's Building Instructions, done here in
//! memory over the index tex2ldraw writes (`tex2ldraw-cli index`): the same
//! rules as tex2ldraw's own search, in a few milliseconds.

use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

pub const FORMAT: u64 = 1;

pub struct BiIndex {
    pub moulds: Vec<Value>,
    pub elements: Vec<Value>,
    pub sets: Vec<Value>,
    /// When tex2ldraw made it (seconds since 1970).
    pub made: f64,
    /// Per mould: "<mould> <name>", lower case.
    heads: Vec<String>,
    /// Per element: what a search looks in, lower case.
    words: Vec<String>,
    /// Per set: "<sku> <name>", lower case.
    set_heads: Vec<String>,
    by_mould: HashMap<String, Vec<usize>>,
    by_set: HashMap<String, Vec<usize>>,
}

fn st(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(t) => t.clone(),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// Whether a searched word is in a thing's own name or number (`head`, any
/// part of it) or in what is known of it (`more`, where a number only counts
/// whole: 3626 finds 3626c and 3626cpr12, not element 4136260 or set 36260).
pub fn term_hit(term: &str, head: &str, more: &str) -> bool {
    if head.contains(term) {
        return true;
    }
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
        let v: Value = serde_json::from_str(text).map_err(|e| format!("the search index does not read: {e}"))?;
        if v["format"].as_u64() != Some(FORMAT) {
            return Err("the search index is of another version".into());
        }
        let arr = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let (moulds, elements, sets) = (arr("moulds"), arr("elements"), arr("sets"));
        let set_names: HashMap<String, String> = sets.iter().map(|s| (st(s, "sku"), st(s, "name").to_lowercase())).collect();
        let mut by_mould: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_set: HashMap<String, Vec<usize>> = HashMap::new();
        let mut words = Vec::with_capacity(elements.len());
        for (i, e) in elements.iter().enumerate() {
            by_mould.entry(st(e, "mould")).or_default().push(i);
            let mut w: Vec<String> = e["designs"].as_array().map(|a| a.iter().filter_map(|d| d.as_str().map(str::to_string)).collect()).unwrap_or_default();
            w.extend(["element", "decoration", "name", "part"].iter().map(|k| st(e, k)));
            if let Some(m) = e["sets"].as_object() {
                for sku in m.keys() {
                    by_set.entry(sku.clone()).or_default().push(i);
                    w.push(sku.clone());
                    w.extend(set_names.get(sku).cloned());
                }
            }
            words.push(w.into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n").to_lowercase());
        }
        let heads = moulds.iter().map(|m| format!("{} {}", st(m, "mould"), st(m, "name")).to_lowercase()).collect();
        let set_heads = sets.iter().map(|s| format!("{} {}", st(s, "sku"), st(s, "name")).to_lowercase()).collect();
        Ok(BiIndex { made: v["made"].as_f64().unwrap_or(0.0), moulds, elements, sets, heads, words, set_heads, by_mould, by_set })
    }

    /// Designs by number or name, and the ones an element of which has every
    /// word. Moulds LDraw lacks come first; within that, the design itself by
    /// number, then by its own name, then the most printed.
    pub fn search_parts(&self, query: &str) -> Vec<Value> {
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        let mut out: Vec<(bool, bool, bool, bool, i64, i64, usize)> = vec![];
        for (i, m) in self.moulds.iter().enumerate() {
            let head = &self.heads[i];
            let own = terms.iter().all(|t| head.contains(t));
            let hit = own
                || self.by_mould.get(&st(m, "mould")).is_some_and(|els| {
                    els.iter().any(|&e| terms.iter().all(|t| term_hit(t, head, &self.words[e])))
                });
            if !hit {
                continue;
            }
            let mould = st(m, "mould");
            out.push((
                !m["ldraw"].is_null(),
                mould != q,
                !mould.starts_with(&q),
                !own,
                -m["printed"].as_i64().unwrap_or(0),
                -m["sets"].as_i64().unwrap_or(0),
                i,
            ));
        }
        out.sort();
        out.into_iter().map(|t| self.moulds[t.6].clone()).collect()
    }

    pub fn search_sets(&self, query: &str) -> Vec<Value> {
        let q = query.trim().to_lowercase();
        let terms: Vec<&str> = q.split_whitespace().collect();
        self.sets
            .iter()
            .zip(&self.set_heads)
            .filter(|(_, h)| terms.iter().all(|t| h.contains(t)))
            .map(|(s, _)| s.clone())
            .collect()
    }

    /// Every element (each colour, each print) of a design.
    pub fn mould_elements(&self, mould: &str) -> Vec<Value> {
        self.by_mould.get(mould).map(|v| v.iter().map(|&i| self.elements[i].clone()).collect()).unwrap_or_default()
    }

    /// Every element of a set, most used first.
    pub fn set_elements(&self, sku: &str) -> Vec<Value> {
        let mut v: Vec<&Value> = self.by_set.get(sku).map(|v| v.iter().map(|&i| &self.elements[i]).collect()).unwrap_or_default();
        v.sort_by_key(|e| -e["sets"][sku].as_i64().unwrap_or(0));
        v.into_iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"format":1,"made":0,
      "moulds":[{"mould":"3626","name":"Minifig Head","printed":9,"sets":5,"ldraw":"3626b","element":"1"},
                {"mould":"112021","name":"","printed":1,"sets":1,"ldraw":null,"element":"6528968"}],
      "elements":[{"element":"6528968","design":"112021","designs":["112021"],"mould":"112021","decoration":"1042582",
                   "name":"Minifig Head Special, Simpsons, Krusty the Clown","part":"112021pr0001","sets":{"10352":1}},
                  {"element":"4136260","design":"3626","designs":["3626"],"mould":"3626","decoration":"","name":"Minifig Head",
                   "part":"3626c","sets":{"36260":2}}],
      "sets":[{"sku":"10352","name":"Krusty Burger"},{"sku":"36260","name":"Test"}]}"#;

    #[test]
    fn finds_by_element_words_and_set_names() {
        let ix = BiIndex::parse(SAMPLE).unwrap();
        let ids = |v: Vec<Value>| v.iter().map(|m| st(m, "mould")).collect::<Vec<_>>();
        assert_eq!(ids(ix.search_parts("simpsons")), ["112021"]);
        assert_eq!(ids(ix.search_parts("krusty burger")), ["112021"]);
        // the design's own number; moulds LDraw lacks come first in a list
        assert_eq!(ids(ix.search_parts("")), ["112021", "3626"]);
        assert_eq!(ids(ix.search_parts("3626")), ["3626"]);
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
        assert_eq!(ix.mould_elements("3626").len(), 1);
        assert_eq!(st(&ix.set_elements("10352")[0], "element"), "6528968");
        assert_eq!(ix.search_sets("krusty").len(), 1);
    }
}

#[cfg(test)]
mod timing {
    /// LDPS_BI_INDEX=<file> cargo test --release -- --ignored bi_index_timing --nocapture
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
            println!("{q:?}: {n} in {:?}", t.elapsed());
        }
        let t = std::time::Instant::now();
        println!("sets {} in {:?}", ix.search_sets("star wars").len(), t.elapsed());
    }
}
