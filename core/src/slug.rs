//! Identifier helpers: `The Old Café door` → `the_old_cafe_door`, `last_speaker` → `LastSpeaker`.

/// The plain letter behind an accented Latin one (Latin-1 and Latin Extended-A letters, written as
/// escapes so the source stays ASCII).
fn unaccented(ch: char) -> Option<char> {
    Some(match ch {
        '\u{e0}'..='\u{e5}' | '\u{c0}'..='\u{c5}' | '\u{101}' | '\u{100}' | '\u{103}' | '\u{102}' | '\u{105}' | '\u{104}' => 'a',
        '\u{e7}' | '\u{c7}' | '\u{107}' | '\u{106}' | '\u{10d}' | '\u{10c}' => 'c',
        '\u{10f}' | '\u{10e}' | '\u{111}' | '\u{110}' => 'd',
        '\u{e8}'..='\u{eb}' | '\u{c8}'..='\u{cb}' | '\u{113}' | '\u{112}' | '\u{117}' | '\u{116}' | '\u{119}' | '\u{118}' | '\u{11b}' | '\u{11a}' => 'e',
        '\u{11f}' | '\u{11e}' => 'g',
        '\u{ec}'..='\u{ef}' | '\u{cc}'..='\u{cf}' | '\u{12b}' | '\u{12a}' | '\u{12f}' | '\u{12e}' | '\u{131}' | '\u{130}' => 'i',
        '\u{142}' | '\u{141}' => 'l',
        '\u{f1}' | '\u{d1}' | '\u{144}' | '\u{143}' | '\u{148}' | '\u{147}' => 'n',
        '\u{f2}'..='\u{f6}' | '\u{d2}'..='\u{d6}' | '\u{f8}' | '\u{d8}' | '\u{14d}' | '\u{14c}' | '\u{151}' | '\u{150}' => 'o',
        '\u{159}' | '\u{158}' => 'r',
        '\u{15b}' | '\u{15a}' | '\u{15f}' | '\u{15e}' | '\u{161}' | '\u{160}' => 's',
        '\u{163}' | '\u{162}' | '\u{165}' | '\u{164}' => 't',
        '\u{f9}'..='\u{fc}' | '\u{d9}'..='\u{dc}' | '\u{16b}' | '\u{16a}' | '\u{16f}' | '\u{16e}' | '\u{171}' | '\u{170}' => 'u',
        '\u{fd}' | '\u{dd}' | '\u{ff}' | '\u{178}' => 'y',
        '\u{17a}' | '\u{179}' | '\u{17c}' | '\u{17b}' | '\u{17e}' | '\u{17d}' => 'z',
        _ => return None,
    })
}

pub fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut last_us = true;
    for ch in title.chars() {
        let ch = unaccented(ch).unwrap_or(ch);
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_us = false;
        } else if !last_us {
            out.push('_');
            last_us = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("node");
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

pub fn pascal(name: &str) -> String {
    let mut out = String::new();
    for part in slug(name).split('_').filter(|p| !p.is_empty()) {
        let mut cs = part.chars();
        if let Some(c) = cs.next() {
            out.push(c.to_ascii_uppercase());
            out.extend(cs);
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        assert_eq!(slug("The Old Caf\u{e9} door"), "the_old_cafe_door");
        assert_eq!(slug("  Anne-Marie!! "), "anne_marie");
        assert_eq!(slug("\u{c9}clair \u{dc}ber Se\u{f1}or"), "eclair_uber_senor");
        assert_eq!(slug("7 doors"), "_7_doors");
        assert_eq!(slug("???"), "node");
        assert_eq!(pascal("last_speaker"), "LastSpeaker");
        assert_eq!(pascal("DIFFICULTY"), "Difficulty");
    }
}
