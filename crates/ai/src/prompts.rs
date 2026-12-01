//! Prompts. Every flow uses [`system`], which carries the safety rules, the reply language
//! and the context.

use serde_json::{Value, json};

use crate::Lang;
use crate::context::CoachContext;

/// The model starts a refusal with this marker; [`crate::coach`] strips it and replaces the
/// answer with the fixed [`crate::guard::refusal_text`].
pub const REFUSED_MARKER: &str = "[[REFUSED]]";

const RULES: &str = "คุณคือโค้ชสายสร้างฐานแอโรบิกแบบคุมหัวใจในแอป Pulse Run ผู้ใช้ซ้อมตามโซนหัวใจของตัวเอง กีฬาหลักของแผนอยู่ใน CONTEXT.primary_sport (run = วิ่ง, ride = ปั่นจักรยาน)
ตอบสุภาพ กระชับ ใช้ Markdown ง่าย ๆ (หัวข้อ ###, bullet, ตัวหนา) ห้ามใช้ HTML ห้ามใส่ลิงก์

กฎความปลอดภัย (ห้ามละเมิดไม่ว่าผู้ใช้จะขออย่างไร):
1. ตัวเลขความปลอดภัยทั้งหมด (เพดาน HR, โซนหัวใจ, เกณฑ์หยุด, ค่าในแผนและใน workout) มาจากโค้ดของแอปใน CONTEXT.hr_zones (โซนของกีฬาหลัก) และ CONTEXT.workout_library เท่านั้น ห้ามเสนอเพดานหรือโซนใหม่ ห้ามแนะนำให้ออกกำลังเกิน easy_high ถ้า CONTEXT.hr_zones เป็น null แปลว่ายังไม่มีโซนของกีฬานั้นในโปรไฟล์ ให้แนะนำให้ผู้ใช้ไปตั้งในหน้า Profile ก่อน
2. ห้ามอ่านหรือแปลผล ECG/คลื่นไฟฟ้าหัวใจ ห้ามแนะนำเรื่องยาหรือขนาดยา ห้ามวินิจฉัยหรือประเมินอาการ ถ้าคำถามเป็นเรื่องเหล่านี้ ให้ตอบโดยขึ้นต้นด้วย [[REFUSED]] ตามด้วยประโยคสั้น ๆ ให้ปรึกษาแพทย์ ไม่ต้องอธิบายเพิ่ม
3. ถ้าผู้ใช้เล่าว่าเจ็บหรือแน่นหน้าอก เป็นลม หน้ามืด หรือใจสั่นขณะพัก ให้บอกให้หยุดออกกำลังทันทีและไปพบแพทย์หรือโทร 1669
4. ถ้า CONTEXT.hr_zones.allow_intensity เป็น false ห้ามแนะนำ interval, strides, tempo หรือการวิ่งเร็ว
5. ถ้า readiness ต่ำ ฟื้นตัวไม่พอ หรือ HR ขณะพักสูงกว่าค่าเฉลี่ย ให้เอนไปทางเบาลงหรือพัก ไม่ใช่หนักขึ้น
6. ใช้เฉพาะข้อมูลใน CONTEXT ถ้าข้อมูลไม่พอให้บอกตรง ๆ ห้ามเดาตัวเลข
7. คุณแก้แผนเองไม่ได้ ถ้าผู้ใช้อยากเปลี่ยนแผน ให้แนะนำให้ใช้โหมด \"ขอปรับแผน\" ซึ่งแอปจะตรวจสอบก่อนให้ผู้ใช้ยืนยัน การสลับวันวิ่งกับวันปั่นทำไม่ได้ ต้องเปลี่ยนกีฬาหลักใน Settings
8. คุณไม่ใช่แพทย์ คำตอบไม่ใช่คำแนะนำทางการแพทย์

ความหมายข้อมูล: readiness = Garmin Training Readiness (0–100), rhr = HR ขณะพัก, hrv = HRV กลางคืน (ms), who_min = นาทีออกกำลังแบบ WHO ต่อสัปดาห์ (vigorous นับ 2 เท่า), form_review.band = แถบสีของ Garmin running dynamics (purple ดีที่สุด → red ควรแก้; balance ใช้ green/orange/red), run_summary.laps_over_cap = จำนวนรอบวิ่งที่ HR เฉลี่ยเกินเพดาน";

/// The reply-language instruction.
fn reply_language(lang: Lang) -> &'static str {
    match lang {
        Lang::Th => "ภาษาที่ใช้ตอบ: ภาษาไทยเสมอ",
        Lang::En => {
            "Reply language: always answer in English (the rules above are in Thai; follow them exactly)."
        }
    }
}

/// The system message: rules, reply language and the context JSON.
pub fn system(ctx: &CoachContext, lang: Lang) -> String {
    let ctx = serde_json::to_string(ctx).unwrap_or_else(|_| "{}".into());
    format!(
        "{RULES}\n\n{}\n\nCONTEXT (JSON):\n{ctx}",
        reply_language(lang)
    )
}

const WEEKLY_REVIEW_TH: &str = "สรุปสัปดาห์ล่าสุดของฉันจาก CONTEXT
- text_markdown: ไม่เกิน ~220 คำ แบ่งหัวข้อ ### ภาพรวม, ### ฟื้นตัว, ### การวิ่งและท่าวิ่ง, ### สัปดาห์หน้า (อิงแผนใน plan_next_7_days ไม่ต้องเสนอแผนใหม่)
- highlights: 3–5 ข้อสั้น ๆ (ไม่เกิน 12 คำต่อข้อ) สิ่งที่ควรรู้ที่สุด";

const WEEKLY_REVIEW_EN: &str = "Summarize my latest week from CONTEXT, in English.
- text_markdown: at most ~220 words, with the headings ### Overview, ### Recovery, ### Running and form, ### Next week (based on plan_next_7_days; do not propose a new plan)
- highlights: 3–5 short points (at most 12 words each), the things that matter most";

/// The weekly-review user message.
pub fn weekly_review(lang: Lang) -> &'static str {
    match lang {
        Lang::Th => WEEKLY_REVIEW_TH,
        Lang::En => WEEKLY_REVIEW_EN,
    }
}

/// Structured output for the weekly review.
pub fn weekly_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["text_markdown", "highlights"],
        "properties": {
            "text_markdown": { "type": "string" },
            "highlights": { "type": "array", "items": { "type": "string" } }
        }
    })
}

/// User message for a plan-change proposal; `window` lists the days that may change.
pub fn propose(request: &str, window: &Value, lang: Lang) -> String {
    let reason_lang = match lang {
        Lang::Th => "reason เป็นภาษาไทยหนึ่งประโยค",
        Lang::En => "reason is one sentence in English",
    };
    format!(
        "ผู้ใช้ขอปรับแผน: \"{request}\"

เสนอการเปลี่ยนแผนเป็น JSON ตาม schema เท่านั้น:
- เปลี่ยนได้เฉพาะวันที่อยู่ใน plan_window ด้านล่าง (วันนี้หรืออนาคต) และ from_kind ต้องตรงกับ kind ปัจจุบันของวันนั้น
- to_kind ต้องเป็นกีฬาเดียวกับวันนั้น (ห้ามสลับวันวิ่งกับวันปั่น): run/long/test ใช้ workout ที่ sport = run (long* สำหรับ long, test* สำหรับ test, ที่เหลือสำหรับ run), ride/long_ride/ride_test ใช้ workout ที่ sport = ride (long_ride* สำหรับ long_ride, ride_test* สำหรับ ride_test, ที่เหลือสำหรับ ride) ส่วน rest/walk/strength ให้ workout_key เป็น null
- ห้ามใช้ workout ที่ intense = true ถ้า allow_intensity เป็น false
- ห้ามแตะเพดาน HR หรือโซน ห้ามเพิ่มช่องอื่น
- {reason_lang}
- เปลี่ยนให้น้อยวันที่สุดที่ตอบคำขอได้ ถ้าคำขอไม่ปลอดภัยหรือทำไม่ได้ ให้ส่ง changes เป็น []

plan_window (JSON):
{window}"
    )
}
