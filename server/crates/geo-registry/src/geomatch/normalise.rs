//! Normalisation of place names: case, diacritics, apostrophes, punctuation, spacing and the
//! suffix words that name a level rather than a place ("Embakasi Ward", "Nairobi CBD").

/// Single-word suffixes dropped before matching.
const SUFFIX_WORDS: &[&str] = &["ward", "cbd", "subcounty"];

/// Lower-case the letter and fold common Latin diacritics to their base letter.
fn fold(c: char) -> char {
    match c {
        'à'..='å' => 'a',
        'ç' => 'c',
        'è'..='ë' => 'e',
        'ì'..='ï' => 'i',
        'ñ' => 'n',
        'ò'..='ö' | 'ø' => 'o',
        'ù'..='ü' => 'u',
        'ý' | 'ÿ' => 'y',
        _ => c,
    }
}

/// The matching form of a name: lower case, no diacritics, letters and digits separated by single
/// spaces, apostrophes removed (so "Lang'ata" and "Langata" agree), and suffix words removed.
/// The suffixes are not removed when they are all the name holds.
pub fn normalise(raw: &str) -> String {
    let mut buf = String::with_capacity(raw.len());
    for c in raw.chars() {
        if matches!(c, '\'' | '’' | '`') {
            continue;
        }
        let lower = c.to_lowercase().next().unwrap_or(c);
        let folded = fold(lower);
        if folded.is_alphanumeric() {
            buf.push(folded);
        } else {
            buf.push(' ');
        }
    }
    let tokens: Vec<&str> = buf.split_whitespace().collect();
    let mut kept = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        if t == "sub" && tokens.get(i + 1) == Some(&"county") {
            i += 2;
            continue;
        }
        if !SUFFIX_WORDS.contains(&t) {
            kept.push(t);
        }
        i += 1;
    }
    if kept.is_empty() {
        return tokens.join(" ");
    }
    kept.join(" ")
}

#[cfg(test)]
mod tests {
    use super::normalise;

    #[test]
    fn folds_case_punctuation_and_spacing() {
        assert_eq!(normalise("  Embakasi   NORTH. "), "embakasi north");
        assert_eq!(normalise("Lang'ata"), "langata");
        assert_eq!(normalise("Langata"), "langata");
    }

    #[test]
    fn strips_diacritics() {
        assert_eq!(normalise("Kibêra Ward"), "kibera");
    }

    #[test]
    fn drops_level_suffixes() {
        assert_eq!(normalise("Nairobi CBD"), "nairobi");
        assert_eq!(normalise("Embakasi Ward"), "embakasi");
        assert_eq!(normalise("Kiambu Sub County"), "kiambu");
        assert_eq!(normalise("Kiambu Subcounty"), "kiambu");
    }

    #[test]
    fn keeps_a_name_that_is_only_a_suffix() {
        assert_eq!(normalise("Ward"), "ward");
    }

    #[test]
    fn blank_normalises_to_empty() {
        assert_eq!(normalise("  \t "), "");
        assert_eq!(normalise("..."), "");
    }
}
