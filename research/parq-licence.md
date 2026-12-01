# Can Pulse Run embed PAR-Q+, is there a Thai version, and what is the ACSM fallback?

Ticket: [#3](https://github.com/killernay/Pulse-Run/issues/3) · Map: [#1](https://github.com/killernay/Pulse-Run/issues/1) · Researched 2026-12-01 (all web sources read on that date).

## Question

1. Do the PAR-Q+ copyright terms let us embed it in a free, public (open-source) desktop app? Must it be used unmodified? Is attribution enough, or do we need permission? Can it be translated?
2. Is there an official Thai PAR-Q+?
3. If PAR-Q+ cannot be used: what inputs does the current ACSM pre-participation screening algorithm use, and what outcomes does it give, so that Pulse Run can write its own **Screening** questions?

## Short answer

- **Embedding PAR-Q+: no, not without written permission.** The PAR-Q+ Collaboration's Terms and Conditions require "prior written authorization" to incorporate the instrument into "mobile applications, websites, commercial software, automated screening systems, or other digital platforms". This also covers changes to wording, order, pathways or outcomes, and any translation. Attribution alone does not grant permission. The free licence covers only downloading, printing and handing out the **official, unmodified** PDF. The Collaboration also says it may charge fees for future software integrations. To ask, email `eparmedx@gmail.com` with the purpose, versions, proposed changes, how it will be administered, who will use it, and whether it is commercial.
- **Thai version: no official one.** The Collaboration's translations page lists **THAI (THAILAND)** under "ongoing translations", not among the released languages. An **unofficial** Thai translation of the 2019 PAR-Q+ exists (สมาคมส่งเสริมความรอบรู้ด้านสุขภาพไทย, published via chonlatit.com). It is not listed by the Collaboration, and it falls under the same no-translation-without-permission rule, so Pulse Run should not ship it.
- **ACSM fallback: usable as logic.** The ACSM algorithm (Riebe et al. 2015, MSSE) uses **3 inputs**:
  1. Regular exercise in the last 3 months (≥30 min, moderate intensity, ≥3 days/week).
  2. Known cardiovascular, metabolic (type 1/2 diabetes) or renal disease.
  3. Signs or symptoms suggesting one of those diseases.

  It then gives an outcome based on the **desired intensity**: *medical clearance not necessary*, *clearance needed only before vigorous exercise*, or *clearance recommended before any exercise / stop and seek clearance*. CVD risk factors, age and pulmonary disease are no longer inputs. ACSM's 11th→12th edition crosswalk (2025) lists no change to this algorithm. Copyright protects expression, not procedures or methods (17 U.S.C. §102(b); Thai Copyright Act B.E. 2537 s.6 ¶2). So Pulse Run can write its **own** questions in Thai that implement this logic, cite Riebe et al. 2015, and not copy the ACSM figure verbatim.
- **What this means for the target user (AF):** AF is known cardiac disease. Under ACSM, an active user with AF and no symptoms needs no clearance for moderate exercise, but needs clearance before vigorous exercise (a clearance from the last 12 months counts if symptoms have not changed). An inactive user with AF needs clearance before any exercise. Palpitations are a listed symptom, and any symptom sends the user to "stop and seek clearance". This fits Pulse Run's doctor-set **HR cap** model.

## Details

### 1. PAR-Q+ licence terms

The instrument itself (PAR-Q+ 2025 PDF, [eparmedx.com/wp-content/uploads/2025/01/PARQPlus2025Fillable.pdf](https://eparmedx.com/wp-content/uploads/2025/01/PARQPlus2025Fillable.pdf)):

- Every page reads "Copyright © 2025 PAR-Q+ Collaboration".
- Page 4: "You are encouraged to photocopy the PAR-Q+. You must use the entire questionnaire and NO changes are permitted."
- Page 4 also disclaims liability: "The authors, the PAR-Q+ Collaboration, partner organizations, and their agents assume no liability…".

Official forms page ([eparmedx.com/print-versions-of-par-q/](https://eparmedx.com/print-versions-of-par-q/)):

> "The PAR‑Q+ form, ePARmed-X+, and related resources must remain unaltered and may not be incorporated into electronic surveys, research tools, or any derivative materials without the express written consent of the PAR‑Q+ Collaboration."

Terms and Conditions ([eparmedx.com/about/terms-and-conditions/](https://eparmedx.com/about/terms-and-conditions/)), relevant clauses:

- **Free use:** "Official, unmodified versions … are currently available without charge for eligible individual, clinical, educational, and non-commercial research purposes". Users may "download, print, and administer" them if notices and version info are kept. Even so: "Permission to use an instrument does not automatically authorize its … incorporation into independently developed products or electronic platforms".
- **Digital apps:** "Prior written authorization is also required … to incorporate protected materials into third-party electronic surveys, mobile applications, websites, commercial software, automated screening systems, or other digital platforms."
- **Modification:** this covers "changes to question wording, ordering, screening pathways, risk-stratification procedures, clearance recommendations".
- **Translation:** "translation or adaptation of protected materials for publication or distribution requires prior written authorization".
- **Attribution:** "Acknowledgement or citation of the PAR-Q+ Collaboration does not, in itself, constitute authorization to reproduce protected materials".
- **Names:** an independent tool must not be presented as an official or authorized PAR-Q+, nor claim endorsement.
- **Fees:** the Collaboration "reserves the right to introduce reasonable licensing or service fees for future authorized uses, including … third-party software integration, electronic screening platforms". It also says that permission granted without charge "does not automatically establish an entitlement to perpetual, royalty-free licensing".
- **Requests:** to `eparmedx@gmail.com`. State the purpose, instruments and versions, proposed changes, method of administration, expected users, and whether the use is commercial. A grant spells out the scope, the period, the attribution required and any fees.

Pulse Run would show the questions in its own UI, in Thai, with automatic scoring, and publish them in a public repo. That is an electronic platform, an automated screening system and a translation all at once, so every part of it needs written permission. **[INFERENCE]** An open-source licence would also clash with the terms: the repo would redistribute PAR-Q+ text under terms the Collaboration has not granted. Any permission would therefore need to cover public redistribution of the text, or the text would have to stay out of the repo.

**[INFERENCE] Option that needs no permission:** link out to the official PDF or the online PAR-Q+ on eparmedx.com, and only record the user's self-reported outcome. Linking does not reproduce the instrument. This has not been checked with the Collaboration, and it still leaves no Thai version.

### 2. Thai version

- The translations page ([eparmedx.com/print-versions-of-par-q/languages/](https://eparmedx.com/print-versions-of-par-q/languages/)) lists these released languages: Brazilian Portuguese, Chinese, English, French (Canadian), German, Gujarati, Malay, Spanish, Turkish and Vietnamese.
- Under "ONGOING TRANSLATIONS" it lists Dutch, Finnish, Greek, Indonesian, Japanese, Korean, Norwegian, Sinhala, Slovenian, Tamil and **THAI (THAILAND)**. **There is no official Thai version yet.**
- The same page says no translation may begin before the Collaboration's "Application to Translate and Validate Form" is filed and written permission is received. Translations are overseen by Dr. Shannon Bredin and Dr. Juliano Schwartz.
- **Unofficial Thai translation:** [chonlatit.com article (นพ.ชลทิศ อุไรฤกษ์กุล, 18 ส.ค. 2562)](https://www.chonlatit.com/bs/issueDisplay.php?category=A04&id=186&issue=Physical%20Activity).
  - It says สมาคมส่งเสริมความรอบรู้ด้านสุขภาพไทย translated the **2019** PAR-Q+ page by page, and that an online Thai PAR-Q+ form exists.
  - The page does not mention permission from the PAR-Q+ Collaboration (**unverified** whether any was obtained).
  - It is not on the Collaboration's list, and it is based on an outdated version (the current one is 2025).
- **Possible path:** become the Thai translation partner, or contact whoever is running the ongoing Thai translation through the Collaboration. Who that is was **not found** in public sources.

### 3. ACSM pre-participation screening algorithm (fallback)

Primary source: Riebe D, Franklin BA, Thompson PD, Garber CE, Whitfield GP, Magal M, Pescatello LS. *Updating ACSM's Recommendations for Exercise Preparticipation Health Screening.* Med Sci Sports Exerc. 2015;47(11):2473-9. doi:[10.1249/MSS.0000000000000664](https://doi.org/10.1249/MSS.0000000000000664) · [PubMed 26473759](https://pubmed.ncbi.nlm.nih.gov/26473759/) · author-deposited full text: [Columbia Academic Commons](https://academiccommons.columbia.edu/doi/10.7916/D84J0RZF/download). There is an erratum: MSSE 2016;48(3):579. Its content was not checked.

The algorithm figure is reproduced with permission in Whitfield GP, Riebe D, Magal M, Liguori G. *Applying the ACSM Preparticipation Screening Algorithm to U.S. adults, NHANES 2001–04.* MSSE 2017;49(10):2056-63 ([PMC7059860](https://pmc.ncbi.nlm.nih.gov/articles/PMC7059860/), Figure 1). The logic below was read directly from that figure.

**What is no longer used** (Riebe 2015, Table 1 and text):

- CVD risk-factor counting and low/moderate/high risk classes.
- Age on its own: "referral … solely on the basis of age has been shown to result in superfluous health care referrals".
- Pulmonary disease: people with it "are not automatically referred".
- In place of a medical exam or exercise test, the algorithm says "medical clearance" (approval from a health care professional). The clinician decides what tests, if any, are needed.

**Inputs:**

| # | Input | Definition (Riebe 2015 Fig. 2 footnotes) |
|---|---|---|
| A | Participates in regular exercise | "planned, structured physical activity at least 30 min at moderate intensity on at least 3 d·wk⁻¹ for at least the last 3 months" |
| B | Known CV, metabolic or renal disease | CV = cardiac, peripheral vascular or cerebrovascular disease. Metabolic = type 1 or type 2 diabetes. Renal disease. |
| C | Signs or symptoms suggesting B (at rest or during activity) | pain or discomfort in the chest, neck, jaw, arms or other areas that may come from ischaemia; shortness of breath at rest or with mild exertion; dizziness or syncope; orthopnoea or paroxysmal nocturnal dyspnoea; ankle oedema; palpitations or tachycardia; intermittent claudication; known heart murmur; unusual fatigue or shortness of breath with usual activities |
| D | Desired intensity | Light: 30–<40 % HRR or VO₂R, 2–<3 METs, RPE 9–11. Moderate: 40–<60 % HRR, 3–<6 METs, RPE 12–13. Vigorous: ≥60 % HRR, ≥6 METs, RPE ≥14. |

**Outcomes** (six branches, from the figure):

| A: regular exercise? | B / C | Medical clearance | Recommendation |
|---|---|---|---|
| No | No disease, no symptoms | Not necessary | Light to moderate recommended; may progress gradually to vigorous per ACSM guidelines |
| No | Known disease, no symptoms | **Recommended** | After clearance, light to moderate; progress gradually as tolerated |
| No | Any symptoms (whatever the disease status) | **Recommended** | After clearance, light to moderate; progress gradually as tolerated |
| Yes | No disease, no symptoms | Not necessary | Continue moderate or vigorous; progress gradually |
| Yes | Known disease, no symptoms | Not necessary for moderate; **recommended before vigorous** (a clearance from the last 12 months counts if signs/symptoms have not changed) | Continue moderate; after clearance, may progress |
| Yes | Any symptoms | **Discontinue exercise and seek medical clearance** | May return after clearance; progress gradually |

Riebe 2015 adds the following in its text:

- Active people with known disease who were cleared within the last 12 months need not see their provider again to continue moderate exercise "unless they develop resting or exertional symptoms … or experience a change in health status".
- Active people who develop symptoms should "discontinue exercise and seek medical clearance before resuming exercise of any intensity".
- The paper calls the algorithm "not a replacement for sound clinical judgment".
- The figure covers **aerobic** exercise ("logic model for aerobic exercise participation").

**Is it still current?** ACSM's *Guidelines for Exercise Testing and Prescription*, 12th ed. (2025), has a chapter 2 renamed "Preparticipation Evaluation". The official ACSM [GETP 11→12 crosswalk](https://acsm.org/wp-content/uploads/2025/03/GETP11-12-crosswalk.pdf) lists only two changes to that chapter: the title, and a new Figure 2.2 (a sample incident report form). It lists no change to the screening algorithm. **[INFERENCE]** The 2015 algorithm is still ACSM's current one. The 12th edition text itself is paywalled and was not read (**unverified**).

### 4. Writing our own Screening questions from the ACSM logic

- **Law:** copyright does not cover "any idea, procedure, process, system, method of operation, concept, principle, or discovery". Sources: [17 U.S.C. §102(b)](https://www.law.cornell.edu/uscode/text/17/102), and Thai Copyright Act B.E. 2537 s.6 ¶2: "การคุ้มครองลิขสิทธิ์ไม่คลุมถึงความคิด หรือขั้นตอน กรรมวิธีหรือระบบ หรือวิธีใช้หรือทำงาน …" ([Wikisource text of the Act](https://th.wikisource.org/wiki/พระราชบัญญัติลิขสิทธิ์_พ.ศ._2537)).
- **[INFERENCE, not legal advice]** Pulse Run may implement the A/B/C/D decision logic with its own Thai wording and cite Riebe et al. 2015. It should not copy the ACSM figure or box text verbatim, and it must not call the result "PAR-Q+" or "ACSM-approved".
- **Inputs:**
  - A: ask about the last 3 months of exercise and pre-fill from Garmin history where it exists.
  - B: map from the user's **Condition** list, plus an explicit question.
  - C: a checklist built from the symptom list above. For AF users, palpitations need careful wording, because known AF with stable, managed palpitations is different from new or worsening symptoms. That nuance is **not** in the ACSM figure and would be a product decision, ideally made with a clinician.
  - D: the planned intensity. This maps onto the doctor-set **HR cap** (e.g. a cap below the vigorous threshold of 60 % HRR means "moderate").
- **Not covered by ACSM** (PAR-Q+ asks about these, ACSM does not): musculoskeletal problems, pregnancy, temporary illness, uncontrolled hypertension (BP ≥160/90 in PAR-Q+ follow-up 4b), and respiratory disease. These are general safety facts, not PAR-Q+ text, so Pulse Run could add its own questions on them. **[INFERENCE]**

## Sources

- PAR-Q+ 2025 (fillable PDF): https://eparmedx.com/wp-content/uploads/2025/01/PARQPlus2025Fillable.pdf
- PAR-Q+ official forms page: https://eparmedx.com/print-versions-of-par-q/
- PAR-Q+ Terms and Conditions: https://eparmedx.com/about/terms-and-conditions/
- PAR-Q+ translations page: https://eparmedx.com/print-versions-of-par-q/languages/
- Unofficial Thai translation (2019): https://www.chonlatit.com/bs/issueDisplay.php?category=A04&id=186&issue=Physical%20Activity
- Riebe et al. 2015: https://doi.org/10.1249/MSS.0000000000000664 · full text https://academiccommons.columbia.edu/doi/10.7916/D84J0RZF/download
- Whitfield et al. 2017 (algorithm figure): https://pmc.ncbi.nlm.nih.gov/articles/PMC7059860/
- ACSM GETP 11→12 crosswalk: https://acsm.org/wp-content/uploads/2025/03/GETP11-12-crosswalk.pdf
- 17 U.S.C. §102: https://www.law.cornell.edu/uscode/text/17/102
- Thai Copyright Act B.E. 2537 (Wikisource): https://th.wikisource.org/wiki/พระราชบัญญัติลิขสิทธิ์_พ.ศ._2537
