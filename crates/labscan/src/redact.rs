//! Keeps only the results table of a report's text before it is sent to AI. Rule-based, in
//! Thai and English:
//!
//! - lines naming the patient or the place (name, HN/VN/AN, ID card, hospital or clinic,
//!   address, phone, e-mail, birth date, age, sex, doctor, ward, request numbers) are
//!   dropped, as are lines with long digit runs (identifiers, phone numbers);
//! - a dropped line that also states the collection or report date gives back just that
//!   date (`วันที่ตรวจ: 15/11/2569`), which the extraction needs;
//! - of the remaining lines only those with a number are kept (result rows), so titles and
//!   unlabelled names or hospital names never pass.
//!
//! The UI shows the output verbatim ("Show what will be sent to AI"). [`results_only`] is
//! idempotent, so the AI command can apply it again to whatever the UI sends.

use std::sync::LazyLock;

use regex::Regex;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid redaction pattern")
}

/// Labels and words that mark a header line.
static SENSITIVE: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // Thai labels: name, patient, ID, address parts, phone, birth date, age, sex, place,
        // doctor and staff, ward, insurance rights, e-mail.
        r"ชื่อ|นามสกุล|ผู้ป่วย|ผู้รับบริการ|คนไข้|เลขประจำตัว|เลขที่บัตร|บัตรประ|ประชาชน|หนังสือเดินทาง",
        r"ที่อยู่|บ้านเลขที่|หมู่บ้าน|ตำบล|อำเภอ|จังหวัด|แขวง|ถนน|ซอย|รหัสไปรษณีย์|ไปรษณีย์",
        r"โทร|มือถือ|แฟกซ์|โทรสาร|อีเมล|เกิด|อายุ|เพศ",
        r"โรงพยาบาล|รพ\.|คลินิก|ศูนย์การแพทย์|สถานพยาบาล|สถาบัน|แพทย์|ผู้สั่ง|ผู้ตรวจ|ผู้รายงาน|ผู้รับรอง|ผู้อนุมัติ|เจ้าหน้าที่|นักเทคนิค|หอผู้ป่วย|ห้องตรวจ|แผนก|สิทธิ",
        r"เลขที่ใบ|เลขที่ตัวอย่าง|เลขที่สั่ง|เลขที่ห้อง",
        // English labels (case-insensitive).
        r"(?i)\b(?:names?|patient|surname|first ?name|last ?name|national|passport|citizen|address|street|road|rd\.|soi|district|province|sub-?district|postal|zip|tel|telephone|phone|mobile|fax|e-?mail|dob|birth|born|age|sex|gender|hospital|clinic|medical cent(?:er|re)|healthcare|physician|doctor|dr\.?|requested|ordered|reported|approved|verified|authori[sz]ed|technologist|technician|ward|department|dept|room|insurance|payer|accession|episode)\b",
        r"(?i)\b(?:lab|request|order|specimen|sample|visit|case|ref(?:erence)?)\.? ?(?:no|number|#)\b",
        // Identifier codes, upper case only so the English word "an" passes.
        r"\b(?:HN|VN|AN|MRN|EN|ID|CID|PID)\b",
        // Name titles before a name.
        r"(?:^|[\s:：])(?:นาย|นางสาว|นาง|น\.ส\.|ด\.ช\.|ด\.ญ\.|เด็กชาย|เด็กหญิง)",
        r"\b(?:Mr|Mrs|Ms|Miss|Mstr|Master)\.?\s+\p{L}",
        // E-mail addresses, long digit runs, phone numbers, page markers.
        r"\S+@\S+\.\S+",
        r"[0-9๐-๙]{6,}",
        r"\b0[0-9]{1,2}[- ]?[0-9]{3}[- ]?[0-9]{3,4}\b",
        r"(?i)^(?:page|หน้า(?:ที่)?)\s*[0-9]+",
    ]
    .iter()
    .map(|p| re(p))
    .collect()
});

/// A collection or report date inside a header line: label, then the date.
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?ix)
        (?P<label>
            วันที่(?:ตรวจ|เก็บ(?:ตัวอย่าง|สิ่งส่งตรวจ)?|รับ(?:ตัวอย่าง|สิ่งส่งตรวจ)?|รายงาน(?:ผล)?|ออกผล)?
          | collect(?:ed|ion)(?:\s+date)?
          | specimen\s+date
          | received(?:\s+date)?
          | report(?:ed)?(?:\s+date)?
          | date
        )
        \s*[:：]?\s*
        (?P<date>
            [0-9]{1,2}[/.\-][0-9]{1,2}[/.\-][0-9]{2,4}
          | [0-9]{4}-[0-9]{2}-[0-9]{2}
          | [0-9]{1,2}\s*(?:[ก-๛]{1,4}\.(?:[ก-๛]{1,2}\.)?|[ก-๛]{4,10}|[A-Za-z]{3,9}\.?)\s*[0-9]{2,4}
        )")
});

/// A line is a candidate result row only if it has a number.
static NUMBER: LazyLock<Regex> = LazyLock::new(|| re(r"[0-9๐-๙]"));

fn sensitive(line: &str) -> bool {
    SENSITIVE.iter().any(|r| r.is_match(line))
}

/// The dates a header line states (never a birth date: those labels are not matched).
fn salvaged_dates(line: &str) -> Vec<String> {
    DATE.captures_iter(line)
        .filter(|c| {
            // "Date of birth 01/01/1980" does not match (the date must follow the label), but
            // "Birth date 01/01/1980" would: its label is preceded by a birth word.
            let start = c.get(0).map_or(0, |m| m.start());
            let before = line[..start].to_lowercase();
            !(before.trim_end().ends_with("birth") || before.trim_end().ends_with("เกิด"))
        })
        .map(|c| format!("{}: {}", c["label"].trim(), c["date"].trim()))
        .collect()
}

/// The lines of `text` that may be sent to AI, joined with `\n`.
pub fn results_only(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if sensitive(line) {
            out.extend(salvaged_dates(line));
        } else if NUMBER.is_match(line) {
            out.push(line.to_owned());
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::results_only;

    /// Fictional report, Thai layout (all names and numbers made up).
    const THAI: &str = "\
โรงพยาบาลสมมติ อินเตอร์เนชั่นแนล
123/45 ถนนตัวอย่าง แขวงทดสอบ เขตสมมติ กรุงเทพฯ 10110 โทร 02-123-4567
ใบรายงานผลการตรวจทางห้องปฏิบัติการ (Laboratory Report)
ผู้ป่วย: นายสมมติ ตัวอย่าง HN: 0000000 VN: 6611223 วันที่ตรวจ: 15/11/2569
วันเกิด 01/02/2520 อายุ 49 ปี เพศ ชาย
นางสาวทดลอง ใจดี
แพทย์ผู้สั่งตรวจ: พญ.ตัวอย่าง
รายการตรวจ (Test)\tผลตรวจ (Result)\tหน่วย (Unit)\tค่าปกติ (Reference)
น้ำตาลในเลือด (FBS)\t98\tmg/dL\t70-100
แอลดีแอล (LDL-C)\t131\tmg/dL\t< 130
ฮีโมโกลบิน (Hemoglobin)\t14.2\tg/dL\t13.0-17.0
ฮีโมโกลบินเอวันซี (HbA1c)\t5.6\t4.0-6.0
หมายเหตุ: ข้อมูลสมมติ
หน้า 1/1";

    /// Fictional report, English layout.
    const ENGLISH: &str = "\
Example General Hospital
99 Sample Road, Example District, Bangkok 10500   Tel. +66 2 000 0000
LABORATORY REPORT
Patient Name: Mr. John Example        Sex: M      Age: 52 Y
HN: 12-345678   VN: 0099   Lab No. 2611150042
Date of birth: 03/04/1974
Collected: 2026-11-15 08:10    Reported: 2026-11-15 13:02
Requested by: Dr. Sample
Test\tResult\tUnit\tReference
Creatinine\t0.92\tmg/dL\t0.67-1.17
Potassium\t4.1\tmmol/L\t3.5-5.1
TSH\t2.35\tuIU/mL\t0.27-4.20
Contact: someone@example.org
Page 1 of 1";

    fn assert_absent(out: &str, words: &[&str]) {
        for w in words {
            assert!(!out.contains(w), "{w:?} leaked into:\n{out}");
        }
    }

    #[test]
    fn thai_header_lines_are_dropped_and_results_kept() {
        let out = results_only(THAI);
        assert_absent(
            &out,
            &[
                "สมมติ ตัวอย่าง",
                "0000000",
                "6611223",
                "HN",
                "VN",
                "โรงพยาบาล",
                "ถนน",
                "02-123-4567",
                "01/02/2520",
                "ทดลอง",
                "แพทย์",
            ],
        );
        assert_eq!(
            out,
            "วันที่ตรวจ: 15/11/2569\n\
             น้ำตาลในเลือด (FBS)\t98\tmg/dL\t70-100\n\
             แอลดีแอล (LDL-C)\t131\tmg/dL\t< 130\n\
             ฮีโมโกลบิน (Hemoglobin)\t14.2\tg/dL\t13.0-17.0\n\
             ฮีโมโกลบินเอวันซี (HbA1c)\t5.6\t4.0-6.0"
        );
    }

    #[test]
    fn english_header_lines_are_dropped_and_results_kept() {
        let out = results_only(ENGLISH);
        assert_absent(
            &out,
            &[
                "John",
                "Example",
                "12-345678",
                "0099",
                "2611150042",
                "Hospital",
                "Sample Road",
                "03/04/1974",
                "someone@",
                "Dr.",
            ],
        );
        assert_eq!(
            out,
            "Collected: 2026-11-15\n\
             Reported: 2026-11-15\n\
             Creatinine\t0.92\tmg/dL\t0.67-1.17\n\
             Potassium\t4.1\tmmol/L\t3.5-5.1\n\
             TSH\t2.35\tuIU/mL\t0.27-4.20"
        );
    }

    #[test]
    fn idempotent() {
        for text in [THAI, ENGLISH] {
            let once = results_only(text);
            assert_eq!(results_only(&once), once);
        }
    }

    #[test]
    fn thai_month_dates_are_salvaged_but_not_birth_dates() {
        let out = results_only("ชื่อ นายก ข วันที่รายงานผล 16 พ.ย. 2569\nBirth date 01/01/1980 HN 1");
        assert_eq!(out, "วันที่รายงานผล: 16 พ.ย. 2569");
    }
}
