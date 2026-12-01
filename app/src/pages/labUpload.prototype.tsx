// PROTOTYPE (throwaway, branch prototype/lab-upload only).
// Three structurally different variants of "upload a check-up report → local OCR → AI extracts → user reviews → save",
// mounted in Settings → Import data, switchable via ?variant=A|B|C. All data is a fictional stub; nothing is read or saved.
import { useEffect, useState } from 'react';
import { PrototypeSwitcher, readVariant } from '../components/PrototypeSwitcher';

type Row = { key: string; name: string; value: string; unit: string; ref: string; flag?: 'H' | 'L'; issue?: string; region: number };

const STUB: Row[] = [
  { key: 'fbs', name: 'FBS (น้ำตาลหลังอดอาหาร)', value: '118', unit: 'mg/dL', ref: '70–99', flag: 'H', issue: 'OCR อ่านเป็น "1l8" แก้เป็น 118 แล้ว ตรวจกับใบจริง', region: 0 },
  { key: 'hba1c', name: 'HbA1c', value: '6.1', unit: '', ref: '4.0–5.6', flag: 'H', issue: 'ไม่พบหน่วย (น่าจะเป็น %)', region: 1 },
  { key: 'ldl', name: 'LDL', value: '112', unit: 'mg/dL', ref: '<130', issue: 'ช่วงอ้างอิงอ่านเป็น "๔130" แก้เป็น <130 แล้ว', region: 5 },
  { key: 'hb', name: 'Hemoglobin', value: '11.6', unit: 'g/dL', ref: '13.4–16.2', flag: 'L', region: 2 },
  { key: 'mcv', name: 'MCV', value: '70.4', unit: 'fL', ref: '80–100', flag: 'L', region: 3 },
  { key: 'creatinine', name: 'Creatinine', value: '1.1', unit: 'mg/dL', ref: '0.7–1.2', region: 4 },
  { key: 'egfr', name: 'eGFR', value: '72', unit: 'mL/min/1.73m²', ref: '≥90', flag: 'L', region: 6 },
  { key: 'k', name: 'Potassium (K+)', value: '4.1', unit: 'mmol/L', ref: '3.5–5.1', region: 7 },
  { key: 'tsh', name: 'TSH', value: '5.4', unit: 'mIU/L', ref: '0.27–4.2', flag: 'H', region: 8 },
];
const DATE = '16 พ.ย. 2026';
const SENT_TO_AI = STUB.map((r) => `${r.name.split(' ')[0]}  ${r.value} ${r.unit}  (${r.ref})`).join('\n');
const STEPS = ['อ่านไฟล์ในเครื่อง (OCR / PDF text)', 'ตัดหัวกระดาษที่มีชื่อ, HN, VN ออก', 'ส่งเฉพาะตารางค่าแล็บให้ AI แยกค่า', 'เทียบหน่วยและช่วงอ้างอิง'];

const VARIANTS = [
  { key: 'A', name: 'Wizard 4 ขั้น + ภาพใบตรวจข้างกัน' },
  { key: 'B', name: 'ตารางแก้ได้ในหน้า Settings' },
  { key: 'C', name: 'ตรวจทีละค่า' },
];

function useFakeReading(onDone: () => void) {
  const [step, setStep] = useState(-1);
  const start = () => setStep(0);
  useEffect(() => {
    if (step < 0) return;
    if (step >= STEPS.length) { onDone(); return; }
    const t = setTimeout(() => setStep((s) => s + 1), 550);
    return () => clearTimeout(t);
  }, [step]); // eslint-disable-line react-hooks/exhaustive-deps
  return { step, start, reset: () => setStep(-1) };
}

function Progress({ step }: { step: number }) {
  return (
    <ol className="field-help" style={{ margin: '8px 0', paddingLeft: 20 }}>
      {STEPS.map((s, i) => <li key={s} style={{ opacity: i <= step ? 1 : 0.4 }}>{i < step ? '✓ ' : i === step ? '… ' : ''}{s}</li>)}
    </ol>
  );
}

function FakeReport({ active }: { active?: number }) {
  return (
    <div style={{ background: '#fff', color: '#111', borderRadius: 8, padding: 12, fontSize: 12, fontFamily: 'serif', minHeight: 300 }}>
      <div style={{ background: '#111', color: '#111', borderRadius: 3, height: 34, marginBottom: 4, position: 'relative' }}>
        <span style={{ position: 'absolute', inset: 0, color: '#fff', fontFamily: 'sans-serif', fontSize: 11, display: 'grid', placeItems: 'center' }}>หัวกระดาษ (ชื่อ / HN / VN) ถูกตัดออก ไม่ส่งให้ AI</span>
      </div>
      <div style={{ textAlign: 'center', margin: '6px 0' }}>ผลตรวจทางห้องปฏิบัติการ · {DATE}</div>
      {STUB.slice().sort((a, b) => a.region - b.region).map((r) => (
        <div key={r.key} style={{ display: 'grid', gridTemplateColumns: '1.6fr .7fr .9fr 1fr', padding: '3px 4px', borderBottom: '1px dotted #bbb',
          background: active === r.region ? 'rgba(255,90,31,.25)' : undefined }}>
          <span>{r.name.split(' ')[0]}</span><span>{r.key === 'fbs' ? '1l8' : r.value}</span><span>{r.key === 'hba1c' ? '' : r.unit}</span><span>{r.key === 'ldl' ? '๔130' : r.ref}</span>
        </div>
      ))}
    </div>
  );
}

function SentPreview() {
  return (
    <details style={{ margin: '8px 0' }}>
      <summary className="field-help" style={{ cursor: 'pointer' }}>ดูสิ่งที่จะส่งให้ AI (ไม่มีชื่อ, HN, VN, ชื่อโรงพยาบาล)</summary>
      <pre style={{ background: 'var(--surface-2)', padding: 10, borderRadius: 8, fontSize: 12, whiteSpace: 'pre-wrap' }}>{SENT_TO_AI}</pre>
    </details>
  );
}

function ManualForm({ onBack }: { onBack: () => void }) {
  return (
    <div>
      <p className="field-help">กรอกเองจากใบผลตรวจ (ใช้เมื่อไม่มีคีย์ AI หรืออ่านไฟล์ไม่ได้) · วันที่ตรวจ <input defaultValue="" placeholder="เช่น 16/11/2026" /></p>
      <table className="data-table"><thead><tr><th className="l">รายการ</th><th>ค่า</th><th>หน่วย</th></tr></thead>
        <tbody>{STUB.map((r) => <tr key={r.key}><td className="l">{r.name}</td><td><input style={{ width: 80 }} /></td><td>{r.unit || '%'}</td></tr>)}</tbody>
      </table>
      <div style={{ display: 'flex', gap: 8, marginTop: 8 }}><button className="btn" onClick={onBack}>กลับ</button><button className="btn-primary">บันทึก (ตัวอย่าง)</button></div>
    </div>
  );
}

// ---------- Variant A: wizard with the report image beside the fields ----------
function VariantA() {
  const [phase, setPhase] = useState<'pick' | 'read' | 'review' | 'done' | 'manual'>('pick');
  const [active, setActive] = useState<number | undefined>();
  const reading = useFakeReading(() => setPhase('review'));
  const stepNo = { pick: 1, read: 2, review: 3, done: 4, manual: 1 }[phase];
  return (
    <div>
      <div style={{ display: 'flex', gap: 6, marginBottom: 12 }}>
        {['เลือกไฟล์', 'อ่านค่า', 'ตรวจทาน', 'บันทึก'].map((s, i) => (
          <div key={s} style={{ flex: 1, borderTop: `3px solid ${i + 1 <= stepNo ? 'var(--brand)' : 'var(--border)'}`, paddingTop: 4, fontSize: 12 }}>ขั้น {i + 1} · {s}</div>
        ))}
      </div>
      {phase === 'pick' && (
        <div style={{ border: '2px dashed var(--border)', borderRadius: 12, padding: 28, textAlign: 'center' }}>
          <p>ลากรูปหรือ PDF ใบผลตรวจมาวาง หรือ</p>
          <button className="btn-primary" onClick={() => { setPhase('read'); reading.start(); }}>เลือกไฟล์ (ตัวอย่าง)</button>
          <p className="field-help">อ่านในเครื่องนี้ก่อน ส่งให้ AI เฉพาะตารางค่าแล็บ · <a href="#" onClick={(e) => { e.preventDefault(); setPhase('manual'); }}>กรอกเองแทน</a></p>
        </div>
      )}
      {phase === 'manual' && <ManualForm onBack={() => setPhase('pick')} />}
      {phase === 'read' && <div><Progress step={reading.step} /><SentPreview /></div>}
      {phase === 'review' && (
        <div style={{ display: 'grid', gridTemplateColumns: '1fr 1.2fr', gap: 16 }}>
          <FakeReport active={active} />
          <div>
            <p className="field-help">วันที่ตรวจ: <b>{DATE}</b> · แตะแต่ละค่าเพื่อดูตำแหน่งในใบ · ค่าที่มี ⚠ ต้องตรวจ</p>
            {STUB.map((r) => (
              <div key={r.key} onMouseEnter={() => setActive(r.region)} style={{ display: 'grid', gridTemplateColumns: '1.5fr .8fr .9fr', gap: 8, alignItems: 'center', padding: '6px 0', borderBottom: '1px solid var(--border)' }}>
                <span>{r.issue ? '⚠ ' : ''}{r.name}<div className="field-help">{r.issue}</div></span>
                <input defaultValue={r.value} style={{ width: '100%' }} />
                <input defaultValue={r.unit} placeholder="หน่วย?" style={{ width: '100%', borderColor: r.unit ? undefined : 'var(--warn)' }} />
              </div>
            ))}
            <SentPreview />
            <button className="btn-primary" style={{ marginTop: 10 }} onClick={() => setPhase('done')}>ยืนยันและบันทึก</button>
          </div>
        </div>
      )}
      {phase === 'done' && <p className="status-good">บันทึก {STUB.length} ค่าแล้ว (ตัวอย่าง) · <a href="#" onClick={(e) => { e.preventDefault(); setPhase('pick'); reading.reset(); }}>เริ่มใหม่</a></p>}
    </div>
  );
}

// ---------- Variant B: inline editable table inside the Settings card ----------
function VariantB() {
  const [rows, setRows] = useState<Row[] | null>(null);
  const [ack, setAck] = useState<Record<string, boolean>>({});
  const [saved, setSaved] = useState(false);
  const reading = useFakeReading(() => setRows([...STUB]));
  const pending = (rows ?? []).filter((r) => r.issue && !ack[r.key]).length;
  return (
    <div>
      {!rows && reading.step < 0 && (
        <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
          <button className="btn" onClick={reading.start}>เลือกรูปหรือ PDF ใบผลตรวจ… (ตัวอย่าง)</button>
          <button className="btn" onClick={() => setRows([])}>กรอกเอง</button>
          <span className="field-help">อ่านในเครื่อง ส่งให้ AI เฉพาะตาราง ไม่มีชื่อหรือ HN</span>
        </div>
      )}
      {!rows && reading.step >= 0 && <Progress step={reading.step} />}
      {rows && !saved && (
        <>
          {pending > 0 && <p className="status-warn">มี {pending} ค่าที่ AI ไม่แน่ใจ ตรวจกับใบจริงแล้วกด "ถูกแล้ว" ก่อนบันทึก</p>}
          <p className="field-help">วันที่ตรวจ <input defaultValue={rows.length ? DATE : ''} placeholder="วันที่ตรวจ" style={{ width: 130 }} /></p>
          <table className="data-table">
            <thead><tr><th className="l">รายการ</th><th>ค่า</th><th>หน่วย</th><th>ช่วงปกติ</th><th></th><th className="l">สถานะ</th></tr></thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key} style={{ background: r.issue && !ack[r.key] ? 'rgba(224,161,0,.12)' : undefined }}>
                  <td className="l">{r.name}</td>
                  <td><input defaultValue={r.value} style={{ width: 70 }} /></td>
                  <td><input defaultValue={r.unit} placeholder="?" style={{ width: 110 }} /></td>
                  <td>{r.ref}</td><td>{r.flag ?? ''}</td>
                  <td className="l">{r.issue ? (ack[r.key] ? <span className="status-good">ตรวจแล้ว</span> : <span>⚠ {r.issue} <button className="btn" onClick={() => setAck({ ...ack, [r.key]: true })}>ถูกแล้ว</button></span>) : <span className="field-help">อ่านได้ชัด</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <div style={{ display: 'flex', gap: 8, marginTop: 8 }}>
            <button className="btn" onClick={() => setRows([...rows, { key: 'new' + rows.length, name: 'รายการใหม่', value: '', unit: '', ref: '', region: -1 }])}>+ เพิ่มรายการ</button>
            <button className="btn-primary" disabled={pending > 0} onClick={() => setSaved(true)}>บันทึกทั้งหมด</button>
          </div>
          {rows.length > 0 && <SentPreview />}
        </>
      )}
      {saved && <p className="status-good">บันทึกแล้ว (ตัวอย่าง) · <a href="#" onClick={(e) => { e.preventDefault(); setRows(null); setSaved(false); setAck({}); reading.reset(); }}>เริ่มใหม่</a></p>}
    </div>
  );
}

// ---------- Variant C: one value at a time, uncertain ones first ----------
function VariantC() {
  const order = [...STUB].sort((a, b) => Number(!!b.issue) - Number(!!a.issue));
  const [i, setI] = useState(-1);
  const [manual, setManual] = useState(false);
  const reading = useFakeReading(() => setI(0));
  if (manual) return <ManualForm onBack={() => setManual(false)} />;
  if (i < 0) {
    return reading.step < 0 ? (
      <div style={{ textAlign: 'center', padding: 20 }}>
        <button className="btn-primary" onClick={reading.start}>ถ่ายรูปหรือเลือกไฟล์ใบผลตรวจ (ตัวอย่าง)</button>
        <p className="field-help">แอปจะให้ตรวจทีละค่า ค่าที่ไม่แน่ใจขึ้นก่อน · <a href="#" onClick={(e) => { e.preventDefault(); setManual(true); }}>กรอกเองแทน</a></p>
      </div>
    ) : <Progress step={reading.step} />;
  }
  if (i >= order.length) return <p className="status-good">ตรวจครบ {order.length} ค่า บันทึกแล้ว (ตัวอย่าง) · <a href="#" onClick={(e) => { e.preventDefault(); setI(-1); reading.reset(); }}>เริ่มใหม่</a></p>;
  const r = order[i];
  return (
    <div style={{ maxWidth: 560, margin: '0 auto' }}>
      <div style={{ display: 'flex', gap: 4, marginBottom: 10 }}>{order.map((_, k) => <span key={k} style={{ flex: 1, height: 4, borderRadius: 2, background: k < i ? 'var(--good)' : k === i ? 'var(--brand)' : 'var(--border)' }} />)}</div>
      <p className="field-help">ค่าที่ {i + 1} จาก {order.length} · วันที่ตรวจ {DATE}</p>
      <div style={{ background: '#fff', color: '#111', borderRadius: 8, padding: '8px 12px', fontFamily: 'serif', marginBottom: 12 }}>
        ส่วนของใบตรวจ: {r.name.split(' ')[0]} &nbsp; <b>{r.key === 'fbs' ? '1l8' : r.value}</b> {r.key === 'hba1c' ? '' : r.unit} &nbsp; ({r.key === 'ldl' ? '๔130' : r.ref})
      </div>
      <h2 style={{ margin: '4px 0' }}>{r.name}</h2>
      <div style={{ display: 'flex', alignItems: 'baseline', gap: 8 }}>
        <input defaultValue={r.value} style={{ fontSize: 40, width: 160, fontWeight: 700 }} />
        <input defaultValue={r.unit} placeholder="หน่วย?" style={{ width: 140 }} />
        {r.flag && <span className={r.flag === 'H' ? 'status-warn' : 'status-warn'}>{r.flag === 'H' ? 'สูงกว่าปกติ' : 'ต่ำกว่าปกติ'}</span>}
      </div>
      <p className="field-help">ช่วงปกติ {r.ref}</p>
      {r.issue && <p className="status-warn">⚠ {r.issue}</p>}
      <div style={{ display: 'flex', gap: 8, marginTop: 10 }}>
        <button className="btn-primary" onClick={() => setI(i + 1)}>ถูกต้อง</button>
        <button className="btn" onClick={() => setI(i + 1)}>ไม่ต้องบันทึกค่านี้</button>
        {i > 0 && <button className="btn" onClick={() => setI(i - 1)}>ย้อนกลับ</button>}
      </div>
    </div>
  );
}

export function LabUploadPrototype() {
  const [variant, setVariant] = useState(() => readVariant(VARIANTS.map((v) => v.key)));
  return (
    <div style={{ padding: '12px 0', borderBottom: '1px solid var(--border)' }}>
      <div className="field-label" style={{ marginBottom: 6 }}>ใบผลตรวจสุขภาพ (PROTOTYPE · {VARIANTS.find((v) => v.key === variant)?.name})</div>
      {variant === 'A' && <VariantA key="A" />}
      {variant === 'B' && <VariantB key="B" />}
      {variant === 'C' && <VariantC key="C" />}
      <PrototypeSwitcher variants={VARIANTS} current={variant} onChange={setVariant} />
    </div>
  );
}
