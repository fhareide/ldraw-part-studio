//! Colour table from LDConfig.ldr.

use crate::model::{Colour, Document};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Colours {
    names: HashMap<u32, String>,
}

impl Colours {
    /// Read `0 !COLOUR <name> CODE <n> VALUE ...` lines.
    pub fn parse_ldconfig(text: &str) -> Colours {
        let mut names = HashMap::new();
        for line in Document::parse(text).lines {
            let Some(("!COLOUR", rest)) = line.kind.meta() else { continue };
            let t: Vec<&str> = rest.split_whitespace().collect();
            let Some(name) = t.first() else { continue };
            if let Some(code) = t
                .windows(2)
                .find(|w| w[0] == "CODE")
                .and_then(|w| w[1].parse::<u32>().ok())
            {
                names.insert(code, name.to_string());
            }
        }
        Colours { names }
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn name(&self, code: u32) -> Option<&str> {
        self.names.get(&code).map(String::as_str)
    }

    /// Whether a colour may be used in a file: a known code, 16, 24, or a
    /// direct colour of type 2 (`0x2RRGGBB`).
    pub fn is_valid(&self, c: Colour) -> bool {
        match c {
            Colour::Code(16 | 24) => true,
            Colour::Code(n) => self.names.contains_key(&n),
            Colour::Direct(v) => v >> 24 == 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ldconfig() {
        let c = Colours::parse_ldconfig(
            "0 LDraw.org Configuration File\n0 !COLOUR Black  CODE   0   VALUE #1B2A34   EDGE #2B4354\n0 !COLOUR Trans_Clear CODE 47 VALUE #FCFCFC EDGE #C3C3C3 ALPHA 128\n",
        );
        assert_eq!(c.len(), 2);
        assert_eq!(c.name(47), Some("Trans_Clear"));
        assert!(c.is_valid(Colour::Code(0)));
        assert!(c.is_valid(Colour::Code(16)));
        assert!(!c.is_valid(Colour::Code(9999)));
        assert!(c.is_valid(Colour::Direct(0x2FF0000)));
        assert!(!c.is_valid(Colour::Direct(0x3FF0000)));
    }
}
