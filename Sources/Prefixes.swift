// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation

/// Word beginnings from a Hunspell dictionary (the English and Russian ones bundled in the
/// app, the same as the Windows and Linux versions use), to tell whether some letters can
/// begin a word. Hunspell lists stems and builds the other forms from the affix file:
/// endings, some of which first cut letters off the stem ("ручной" -> "ручн" + "ая"), and in
/// English also prefixes ("un" + "happy"). So the list holds every stem, every stem with
/// its prefixes, and every stem with its cut letters removed, lower case, sorted by bytes.
final class Prefixes {
    private let starts: [[UInt8]]

    init(aff: String, dic: String) {
        var pfx: [(Character, String)] = []
        var cuts = Set<String>()
        var cutsByFlag: [Character: [String]] = [:]
        for line in aff.split(separator: "\n") {
            let f = line.split(whereSeparator: { $0 == " " || $0 == "\t" })
            guard f.count >= 5, let flag = f[1].first else { continue }
            if f[0] == "PFX", f[2] == "0", f[4] == "." {
                pfx.append((flag, String(f[3])))
            } else if f[0] == "SFX", f[2] != "0" {
                let cut = String(f[2])
                if !cuts.contains("\(flag)|\(cut)") {
                    cuts.insert("\(flag)|\(cut)")
                    cutsByFlag[flag, default: []].append(cut)
                }
            }
        }
        var out: [[UInt8]] = []
        out.reserveCapacity(400_000)
        for (i, line) in dic.split(separator: "\n").enumerated() where i > 0 {
            let entry = line.split(whereSeparator: { $0 == " " || $0 == "\t" }).first.map(String.init) ?? ""
            let parts = entry.split(separator: "/", maxSplits: 1)
            guard let w = parts.first, !w.isEmpty else { continue }
            let lower = w.lowercased()
            let flags = parts.count > 1 ? String(parts[1]) : ""
            for (flag, p) in pfx where flags.contains(flag) { out.append(Array((p + lower).utf8)) }
            for flag in flags {
                for cut in cutsByFlag[flag] ?? [] where lower.hasSuffix(cut) {
                    let base = String(lower.dropLast(cut.count))
                    if base.count >= 2 { out.append(Array(base.utf8)) }
                }
            }
            out.append(Array(lower.utf8))
        }
        out.sort { $0.lexicographicallyPrecedes($1) }
        var unique: [[UInt8]] = []
        unique.reserveCapacity(out.count)
        for w in out where unique.last != w { unique.append(w) }
        starts = unique
    }

    /// The bundled dictionary of `lang` ("en", "ru"), nil if the app has none.
    static func bundled(_ lang: String) -> Prefixes? {
        let name = lang == "en" ? "en_US" : lang == "ru" ? "ru_RU" : nil
        guard let name,
              let aff = Bundle.main.url(forResource: name, withExtension: "aff").flatMap({ try? String(contentsOf: $0, encoding: .utf8) }),
              let dic = Bundle.main.url(forResource: name, withExtension: "dic").flatMap({ try? String(contentsOf: $0, encoding: .utf8) })
        else { return nil }
        return Prefixes(aff: aff, dic: dic)
    }

    /// Index of the first entry not before `p`.
    private func lowerBound(_ p: [UInt8]) -> Int {
        var lo = 0, hi = starts.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if starts[mid].lexicographicallyPrecedes(p) { lo = mid + 1 } else { hi = mid }
        }
        return lo
    }

    /// True if some form of a dictionary word begins with `p` (lower case).
    func begins(_ p: String) -> Bool {
        let b = Array(p.utf8)
        let i = lowerBound(b)
        return i < starts.count && starts[i].starts(with: b)
    }

    /// `begins`, or `p` is a stem of 3+ letters followed by more letters: an ending the
    /// dictionary builds ("cats", "столами"). Lenient: for "could this still be a word".
    func mayBegin(_ p: String) -> Bool {
        if begins(p) { return true }
        let chars = Array(p)
        guard chars.count > 3 else { return false }
        for k in 3..<chars.count {
            let b = Array(String(chars[0..<k]).utf8)
            let i = lowerBound(b)
            if i < starts.count && starts[i] == b { return true }
        }
        return false
    }
}
