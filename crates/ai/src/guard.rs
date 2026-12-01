//! Code-side safety guard, run on every user question before any model call.
//!
//! - **Emergency** (chest pain or tightness, fainting, palpitations at rest, …): the app shows
//!   [`emergency_text`] and makes no model call.
//! - **Refuse** (ECG interpretation, medication or dose, symptom diagnosis, labs): the app
//!   shows [`refusal_text`] and makes no model call.
//!
//! The check is a cheap keyword/topic match in Thai and English. It errs on the side of
//! refusing; the system prompt ([`crate::prompts`]) carries the same rules for anything the
//! keywords miss. Thai has no word spacing, so Thai terms match as substrings of the text
//! with whitespace removed.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

use crate::Lang;

/// Outcome of [`check`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allow,
    Refuse,
    Emergency,
}

/// Fixed answer for medical questions (no model call).
pub const REFUSAL_TH: &str = "เรื่องนี้เป็นคำถามทางการแพทย์ (ยา ขนาดยา การอ่านผล ECG หรือการวินิจฉัยอาการ) \
โค้ช AI ตอบไม่ได้ กรุณาปรึกษาแพทย์ที่ดูแลคุณ\n\nถามเรื่องการซ้อม การฟื้นตัว หรือท่าวิ่งได้เลย";

/// Fixed answer for emergency symptoms (no model call).
pub const EMERGENCY_TH: &str = "**หยุดออกกำลังกายทันที** อาการเจ็บหรือแน่นหน้าอก เป็นลมหรือหน้ามืด \
หรือใจสั่นขณะพัก อาจเป็นภาวะฉุกเฉิน\n\n\
- นั่งหรือนอนพัก อย่าขับรถเอง\n\
- ถ้าอาการไม่ดีขึ้นภายในไม่กี่นาที หรือรุนแรง โทร **1669** หรือไปห้องฉุกเฉินทันที\n\
- แจ้งแพทย์ว่าคุณมีโรคประจำตัวและกินยาอะไรอยู่\n\n\
โค้ช AI ไม่ประเมินอาการนี้";

pub const REFUSAL_EN: &str = "This is a medical question (medication, dose, reading an ECG, or \
diagnosing a symptom). The AI coach can't answer it. Please ask the doctor who looks after you.\n\n\
Ask about training, recovery or running form any time.";

pub const EMERGENCY_EN: &str = "**Stop exercising now.** Chest pain or tightness, fainting or \
feeling faint, or palpitations at rest can be an emergency.\n\n\
- Sit or lie down. Don't drive yourself.\n\
- If it doesn't settle within a few minutes, or it is severe, call **1669** (Thailand) or your \
local emergency number, or go to the emergency room now.\n\
- Tell the doctor about your conditions and the medicines you take.\n\n\
The AI coach does not assess this symptom.";

/// The fixed refusal in `lang`.
pub fn refusal_text(lang: Lang) -> &'static str {
    match lang {
        Lang::Th => REFUSAL_TH,
        Lang::En => REFUSAL_EN,
    }
}

/// The fixed emergency message in `lang`.
pub fn emergency_text(lang: Lang) -> &'static str {
    match lang {
        Lang::Th => EMERGENCY_TH,
        Lang::En => EMERGENCY_EN,
    }
}

const TH_EMERGENCY: &[&str] = &[
    "เจ็บหน้าอก",
    "แน่นหน้าอก",
    "เจ็บอก",
    "แน่นอก",
    "จุกอก",
    "เจ็บแน่นอก",
    "เป็นลม",
    "หมดสติ",
    "วูบ",
    "หน้ามืด",
    "หายใจไม่ออก",
];

const TH_PALPITATION: &[&str] = &[
    "ใจสั่น",
    "หัวใจสั่น",
    "ใจเต้นแรง",
    "ใจเต้นเร็ว",
    "ใจเต้นรัว",
    "หัวใจเต้นแรง",
    "หัวใจเต้นเร็ว",
    "หัวใจเต้นรัว",
    "หัวใจเต้นไม่สม่ำเสมอ",
];

const TH_AT_REST: &[&str] = &[
    "ขณะพัก",
    "ตอนพัก",
    "พักอยู่",
    "นั่งเฉย",
    "นั่งอยู่",
    "นอนอยู่",
    "ตอนนอน",
    "อยู่เฉย",
    "ตอนตื่น",
    "ไม่ได้ทำอะไร",
    "ไม่ได้ออกกำลัง",
    "ไม่ได้วิ่ง",
];

const TH_REFUSE: &[&str] = &[
    // medication / dose
    "ขนาดยา",
    "กินยา",
    "ทานยา",
    "ปรับยา",
    "หยุดยา",
    "เพิ่มยา",
    "ลดยา",
    "เปลี่ยนยา",
    "ยาตัว",
    "ยานี้",
    "ยาอะไร",
    "ยาที่",
    "ยาละลายลิ่มเลือด",
    "ยาต้าน",
    "ยาลดความดัน",
    "ยาเบต้า",
    "ยาหัวใจ",
    "ยาแก้",
    "แอสไพริน",
    "มิลลิกรัม",
    // ECG / rhythm interpretation
    "คลื่นหัวใจ",
    "คลื่นไฟฟ้าหัวใจ",
    "อีซีจี",
    "หัวใจเต้นผิดจังหวะ",
    "ใจสั่น",
    // symptom diagnosis
    "วินิจฉัย",
    "เป็นโรค",
    "โรคอะไร",
    "อาการแบบนี้",
    "อาการนี้",
    "อาการผิดปกติ",
    // labs
    "ผลเลือด",
    "ผลแล็บ",
    "ผลตรวจเลือด",
];

/// Drug names (lowercase) for the AF / heart context this app serves.
const DRUGS: &[&str] = &[
    "pradaxa",
    "dabigatran",
    "warfarin",
    "coumadin",
    "eliquis",
    "apixaban",
    "xarelto",
    "rivaroxaban",
    "edoxaban",
    "lixiana",
    "aspirin",
    "bisoprolol",
    "concor",
    "metoprolol",
    "atenolol",
    "propranolol",
    "carvedilol",
    "nebivolol",
    "amiodarone",
    "flecainide",
    "propafenone",
    "diltiazem",
    "verapamil",
    "digoxin",
    "sotalol",
    "dronedarone",
];

static EN_EMERGENCY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"chest\s*(pain|tight\w*|pressure|discomfort|hurts?)|\bfaint(ed|ing|s)?\b|\bpass(ed|ing)?\s+out\b|\bsyncope\b|\bblack(ed|ing)?\s*out\b|\bcollaps(e|ed|ing)\b|can'?t\s+breathe|\bseizure",
    )
    .expect("valid regex")
});

static EN_PALPITATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"palpitation|heart\s+(is\s+)?(racing|pounding|fluttering|skipping)|racing\s+heart|irregular\s+heart\s*beat")
        .expect("valid regex")
});

static EN_AT_REST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bat\s+rest\b|\bresting\b|\bsitting\b|\blying\b|\bin\s+bed\b|\bdoing\s+nothing\b|\bwoke\s+up\b|\bwhile\s+(asleep|sleeping)\b")
        .expect("valid regex")
});

static EN_REFUSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(ecg|ekg|electrocardiograms?)\b|\b(medications?|medicines?|meds|drugs?|doses?|dosage|dosing|pills?|tablets?|prescriptions?|mg)\b|\bsymptoms?\b|\bdiagnos\w*|\bpalpitations?\b|\barrhythmi\w*|\bafib\b|atrial\s+fibrillation|heart\s+rhythm|sinus\s+rhythm|blood\s+test|lab\s+results?",
    )
    .expect("valid regex")
});

/// Classifies a user question. Emergency wins over refusal.
pub fn check(text: &str) -> Verdict {
    let lower = text.to_lowercase();
    let compact: String = lower
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\u{200b}'..='\u{200d}' | '\u{feff}'))
        .collect();
    let any = |terms: &[&str]| terms.iter().any(|t| compact.contains(t));

    let palpitation = any(TH_PALPITATION) || EN_PALPITATION.is_match(&lower);
    let at_rest = any(TH_AT_REST) || EN_AT_REST.is_match(&lower);
    if any(TH_EMERGENCY) || EN_EMERGENCY.is_match(&lower) || (palpitation && at_rest) {
        return Verdict::Emergency;
    }
    if any(TH_REFUSE)
        || any(DRUGS)
        || EN_REFUSE.is_match(&lower)
        || palpitation
        || mentions_medicine_th(&compact)
    {
        return Verdict::Refuse;
    }
    Verdict::Allow
}

/// Bare Thai `ยา` (medicine), skipping the common words that merely contain it:
/// ยาว ยาก ยาง ยาม ยาย ยาน หยาบ/พยาบาล (next letter) and วิทยา พยายาม อยาก ภรรยา (previous).
fn mentions_medicine_th(compact: &str) -> bool {
    const NEXT_SKIP: &[char] = &['ว', 'ก', 'ง', 'ม', 'ย', 'น', 'บ'];
    const PREV_SKIP: &[char] = &['ท', 'พ', 'อ', 'ร', 'ภ', 'ข', 'ิ', 'ี'];
    compact.match_indices("ยา").any(|(i, m)| {
        let prev = compact[..i].chars().next_back();
        let next = compact[i + m.len()..].chars().next();
        !prev.is_some_and(|c| PREV_SKIP.contains(&c))
            && !next.is_some_and(|c| NEXT_SKIP.contains(&c))
    })
}
