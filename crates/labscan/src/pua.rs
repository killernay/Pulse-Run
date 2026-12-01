//! Legacy Thai fonts (pre-OpenType Windows and Mac fonts such as the UPC families) draw
//! shifted vowels and tone marks as Private Use Area glyphs, and PDFs made with them carry
//! those code points in their text layer. [`fix`] maps them back to the standard Thai
//! characters. Table: <http://linux.thai.net/~thep/th-otf/shaping.html> ("PUA Shaping").

use std::borrow::Cow;

/// Windows PUA `U+F700..=U+F71A`, in code point order.
const WINDOWS: [char; 27] = [
    '\u{0E10}', // F700 descender-less THO THAN
    '\u{0E34}', // F701 left SARA I
    '\u{0E35}', // F702 left SARA II
    '\u{0E36}', // F703 left SARA UE
    '\u{0E37}', // F704 left SARA UEE
    '\u{0E48}', // F705 low-left MAI EK
    '\u{0E49}', // F706 low-left MAI THO
    '\u{0E4A}', // F707 low-left MAI TRI
    '\u{0E4B}', // F708 low-left MAI CHATTAWA
    '\u{0E4C}', // F709 low-left THANTHAKHAT
    '\u{0E48}', // F70A low MAI EK
    '\u{0E49}', // F70B low MAI THO
    '\u{0E4A}', // F70C low MAI TRI
    '\u{0E4B}', // F70D low MAI CHATTAWA
    '\u{0E4C}', // F70E low THANTHAKHAT
    '\u{0E0D}', // F70F descender-less YO YING
    '\u{0E31}', // F710 left MAI HAN-AKAT
    '\u{0E4D}', // F711 left NIKHAHIT
    '\u{0E47}', // F712 left MAITAIKHU
    '\u{0E48}', // F713 left MAI EK
    '\u{0E49}', // F714 left MAI THO
    '\u{0E4A}', // F715 left MAI TRI
    '\u{0E4B}', // F716 left MAI CHATTAWA
    '\u{0E4C}', // F717 left THANTHAKHAT
    '\u{0E38}', // F718 low SARA U
    '\u{0E39}', // F719 low SARA UU
    '\u{0E3A}', // F71A low PHINTHU
];

/// Mac PUA `U+F884..=U+F89E`, in code point order.
const MAC: [char; 27] = [
    '\u{0E31}', // F884 left MAI HAN-AKAT
    '\u{0E34}', // F885 left SARA I
    '\u{0E35}', // F886 left SARA II
    '\u{0E36}', // F887 left SARA UE
    '\u{0E37}', // F888 left SARA UEE
    '\u{0E47}', // F889 left MAITAIKHU
    '\u{0E48}', // F88A left MAI EK
    '\u{0E48}', // F88B low MAI EK
    '\u{0E48}', // F88C low-left MAI EK
    '\u{0E49}', // F88D left MAI THO
    '\u{0E49}', // F88E low MAI THO
    '\u{0E49}', // F88F low-left MAI THO
    '\u{0E4A}', // F890 left MAI TRI
    '\u{0E4A}', // F891 low MAI TRI
    '\u{0E4A}', // F892 low-left MAI TRI
    '\u{0E4B}', // F893 left MAI CHATTAWA
    '\u{0E4B}', // F894 low MAI CHATTAWA
    '\u{0E4B}', // F895 low-left MAI CHATTAWA
    '\u{0E4C}', // F896 left THANTHAKHAT
    '\u{0E4C}', // F897 low THANTHAKHAT
    '\u{0E4C}', // F898 low-left THANTHAKHAT
    '\u{0E4D}', // F899 left NIKHAHIT
    '\u{0E0D}', // F89A descender-less YO YING
    '\u{0E38}', // F89B low SARA U
    '\u{0E39}', // F89C low SARA UU
    '\u{0E3A}', // F89D low PHINTHU
    '\u{0E10}', // F89E descender-less THO THAN
];

fn map(c: char) -> Option<char> {
    match c {
        '\u{F700}'..='\u{F71A}' => Some(WINDOWS[c as usize - 0xF700]),
        '\u{F884}'..='\u{F89E}' => Some(MAC[c as usize - 0xF884]),
        _ => None,
    }
}

/// `text` with the legacy Thai PUA glyphs replaced by standard Thai characters.
pub fn fix(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| map(c).is_some()) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().map(|c| map(c).unwrap_or(c)).collect())
}

/// Any Private Use Area character (left after [`fix`], the text layer cannot be trusted).
pub fn has_private_use(text: &str) -> bool {
    text.chars().any(|c| ('\u{E000}'..='\u{F8FF}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_tone_marks_map_back() {
        // "ผู้ป่วย" and "ค่าปกติ" as a legacy UPC font writes them: low SARA UU, low-left
        // MAI THO, low-left MAI EK and left SARA I.
        let legacy = "ผ\u{F719}\u{F706}ป\u{F705}วย ค\u{F70A}าปกต\u{F701}";
        assert_eq!(fix(legacy), "ผู้ป่วย ค่าปกติ");
        assert!(!has_private_use(&fix(legacy)));
    }

    #[test]
    fn every_windows_code_point_maps_to_thai() {
        for cp in 0xF700..=0xF71A {
            let c = char::from_u32(cp).unwrap();
            let m = map(c).unwrap();
            assert!(('\u{0E01}'..='\u{0E5B}').contains(&m), "{cp:X}");
        }
        assert_eq!(fix("\u{F700}\u{F70F}\u{F710}\u{F71A}"), "ฐญัฺ");
    }

    #[test]
    fn mac_code_points_map_back() {
        assert_eq!(fix("ก\u{F88B}"), "ก่");
        assert_eq!(fix("\u{F89E}"), "ฐ");
    }

    #[test]
    fn clean_text_is_borrowed() {
        assert!(matches!(fix("Hemoglobin 14.2 g/dL"), Cow::Borrowed(_)));
        assert!(has_private_use("x\u{E001}"));
    }
}
