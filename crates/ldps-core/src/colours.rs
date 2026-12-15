//! Colour table from LDConfig.ldr.

use crate::model::{Colour, Document};
use std::collections::HashMap;

/// An sRGB colour with alpha, 0-255.
pub type Rgba = [u8; 4];

#[derive(Clone, Debug)]
pub struct ColourDef {
    pub name: String,
    pub value: Rgba,
    pub edge: Rgba,
}

#[derive(Clone, Debug, Default)]
pub struct Colours {
    defs: HashMap<u32, ColourDef>,
}

fn hex_rgb(t: &str) -> Option<[u8; 3]> {
    let h = t.strip_prefix('#').or_else(|| t.strip_prefix("0x"))?;
    let h = h.strip_prefix('2').filter(|r| r.len() == 6).unwrap_or(h);
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn rgba(rgb: [u8; 3], a: u8) -> Rgba {
    [rgb[0], rgb[1], rgb[2], a]
}

/// Used when no colour table is loaded, or a code is unknown.
pub const FALLBACK_MAIN: Rgba = [160, 165, 169, 255];
pub const FALLBACK_EDGE: Rgba = [51, 51, 51, 255];

impl Colours {
    /// Read `0 !COLOUR <name> CODE <n> VALUE #RRGGBB EDGE #RRGGBB|<code> [ALPHA a]` lines.
    pub fn parse_ldconfig(text: &str) -> Colours {
        let mut defs: HashMap<u32, ColourDef> = HashMap::new();
        let mut edge_codes: Vec<(u32, u32)> = vec![];
        for line in Document::parse(text).lines {
            let Some(("!COLOUR", rest)) = line.kind.meta() else { continue };
            let t: Vec<&str> = rest.split_whitespace().collect();
            let Some(name) = t.first() else { continue };
            let get = |k: &str| t.windows(2).find(|w| w[0] == k).map(|w| w[1]);
            let Some(code) = get("CODE").and_then(|c| c.parse::<u32>().ok()) else { continue };
            let alpha = get("ALPHA").and_then(|a| a.parse::<u8>().ok()).unwrap_or(255);
            let value = get("VALUE").and_then(hex_rgb).map(|c| rgba(c, alpha)).unwrap_or(FALLBACK_MAIN);
            let edge = match get("EDGE") {
                Some(e) => match hex_rgb(e) {
                    Some(c) => rgba(c, 255),
                    None => {
                        if let Ok(other) = e.parse::<u32>() {
                            edge_codes.push((code, other));
                        }
                        FALLBACK_EDGE
                    }
                },
                None => FALLBACK_EDGE,
            };
            defs.insert(code, ColourDef { name: name.to_string(), value, edge });
        }
        // EDGE given as another colour code: use that colour's value.
        for (code, other) in edge_codes {
            if let Some(v) = defs.get(&other).map(|d| d.value)
                && let Some(d) = defs.get_mut(&code)
            {
                d.edge = [v[0], v[1], v[2], 255];
            }
        }
        Colours { defs }
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn get(&self, code: u32) -> Option<&ColourDef> {
        self.defs.get(&code)
    }

    /// Every colour, by code.
    pub fn sorted(&self) -> Vec<(u32, &ColourDef)> {
        let mut v: Vec<(u32, &ColourDef)> = self.defs.iter().map(|(k, d)| (*k, d)).collect();
        v.sort_by_key(|(k, _)| *k);
        v
    }

    pub fn name(&self, code: u32) -> Option<&str> {
        self.defs.get(&code).map(|d| d.name.as_str())
    }

    /// Whether a colour may be used in a file: a known code, 16, 24, or a
    /// direct colour of type 2 (`0x2RRGGBB`).
    pub fn is_valid(&self, c: Colour) -> bool {
        match c {
            Colour::Code(16 | 24) => true,
            Colour::Code(n) => self.defs.contains_key(&n),
            Colour::Direct(v) => v >> 24 == 2,
        }
    }

    /// Face colour of a concrete colour (not 16/24).
    pub fn face_rgba(&self, c: Colour) -> Rgba {
        match c {
            Colour::Code(n) => self.defs.get(&n).map_or(FALLBACK_MAIN, |d| d.value),
            Colour::Direct(v) => [(v >> 16) as u8, (v >> 8) as u8, v as u8, 255],
        }
    }

    /// Edge colour belonging to a concrete colour.
    pub fn edge_rgba(&self, c: Colour) -> Rgba {
        match c {
            Colour::Code(n) => self.defs.get(&n).map_or(FALLBACK_EDGE, |d| d.edge),
            Colour::Direct(_) => FALLBACK_EDGE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ldconfig() {
        let c = Colours::parse_ldconfig(
            "0 LDraw.org Configuration File\n0 !COLOUR Black  CODE   0   VALUE #1B2A34   EDGE #808080\n0 !COLOUR Trans_Clear CODE 47 VALUE #FCFCFC EDGE #C3C3C3 ALPHA 128\n0 !COLOUR Odd CODE 99 VALUE #FF0000 EDGE 0\n",
        );
        assert_eq!(c.len(), 3);
        assert_eq!(c.name(47), Some("Trans_Clear"));
        assert_eq!(c.get(47).unwrap().value, [0xFC, 0xFC, 0xFC, 128]);
        assert_eq!(c.get(0).unwrap().edge, [0x80, 0x80, 0x80, 255]);
        assert_eq!(c.get(99).unwrap().edge, [0x1B, 0x2A, 0x34, 255]);
        assert!(c.is_valid(Colour::Code(0)));
        assert!(c.is_valid(Colour::Code(16)));
        assert!(!c.is_valid(Colour::Code(9999)));
        assert!(c.is_valid(Colour::Direct(0x2FF0000)));
        assert!(!c.is_valid(Colour::Direct(0x3FF0000)));
        assert_eq!(c.face_rgba(Colour::Direct(0x2FF8000)), [255, 128, 0, 255]);
    }
}
