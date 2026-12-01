import Vision
import Foundation
let path = CommandLine.arguments[1]
let url = URL(fileURLWithPath: path)
// 1) Classic VNRecognizeTextRequest
let h = VNImageRequestHandler(url: url)
let r = VNRecognizeTextRequest()
r.recognitionLevel = .accurate
r.recognitionLanguages = ["th-TH","en-US"]
r.usesLanguageCorrection = false
try h.perform([r])
var lines: [(CGFloat, CGFloat, String)] = []
for o in r.results ?? [] { if let c = o.topCandidates(1).first { lines.append((o.boundingBox.midY, o.boundingBox.minX, c.string)) } }
// group into rows by Y
lines.sort { $0.0 > $1.0 }
var rows: [[(CGFloat, CGFloat, String)]] = []
for l in lines { if let last = rows.last, abs(last[0].0 - l.0) < 0.012 { rows[rows.count-1].append(l) } else { rows.append([l]) } }
var out = ""
for row in rows { out += row.sorted { $0.1 < $1.1 }.map { $0.2 }.joined(separator: "\t") + "\n" }
try out.write(toFile: path + ".vn.txt", atomically: true, encoding: .utf8)
// 2) RecognizeDocumentsRequest (macOS 26+)
if #available(macOS 26.0, *) {
  let sem = DispatchSemaphore(value: 0)
  Task {
    do {
      var req = RecognizeDocumentsRequest()
      req.textRecognitionOptions.recognitionLanguages = [Locale.Language(identifier: "th-TH"), Locale.Language(identifier: "en-US")]
      req.textRecognitionOptions.useLanguageCorrection = false
      let obs = try await req.perform(on: url)
      var t = ""
      if let doc = obs.first?.document {
        t += "# tables: \(doc.tables.count)\n"
        for tb in doc.tables { for row in tb.rows { t += row.map { $0.content.text.transcript.replacingOccurrences(of: "\n", with: " ") }.joined(separator: "\t") + "\n" }; t += "---\n" }
        t += "# full transcript\n" + doc.text.transcript + "\n"
      }
      try t.write(toFile: path + ".doc.txt", atomically: true, encoding: .utf8)
    } catch { print("doc error", error) }
    sem.signal()
  }
  sem.wait()
}
