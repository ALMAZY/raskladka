// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation

/// Ёфикатор: puts ё into words where it is mandatory ("еще" -> "ещё").
/// Uses the "safe" dictionary of the e2yo project (MIT), bundled as yo-safe.txt.
/// Line format: "стем(окончание1|окончание2)" or a plain word; a leading "_" is ignored.
final class Yo {
    /// е-form (lower case) -> bit mask of positions that take ё.
    private var map: [String: UInt64] = [:]
    private(set) var loaded = false
    let store: Store

    init(store: Store) { self.store = store }

    func load(from url: URL?) {
        guard let url, let text = try? String(contentsOf: url, encoding: .utf8) else { return }
        var m: [String: UInt64] = [:]
        m.reserveCapacity(120_000)
        for raw in text.split(separator: "\n") {
            var line = raw.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("_") { line.removeFirst() }
            guard !line.isEmpty, !line.contains(" ") else { continue }
            var words: [String] = []
            if let open = line.firstIndex(of: "("), let close = line.lastIndex(of: ")") {
                let stem = String(line[..<open])
                let ends = line[line.index(after: open)..<close].split(separator: "|", omittingEmptySubsequences: false)
                words = ends.map { stem + $0 }
            } else {
                words = [line]
            }
            for w in words {
                let lower = Array(w.lowercased())
                guard lower.count <= 64 else { continue }
                var mask: UInt64 = 0
                for (i, c) in lower.enumerated() where c == "ё" { mask |= 1 << UInt64(i) }
                guard mask != 0 else { continue }
                let key = String(lower.map { $0 == "ё" ? "е" : $0 })
                m[key] = mask
            }
        }
        map = m
        loaded = true
    }

    var count: Int { map.count }

    /// Returns the text with ё restored in its word, or nil if nothing to change.
    func apply(_ text: String) -> String? {
        let (pre, core, post) = splitCore(text)
        let lower = core.lowercased()
        guard lower.contains("е"), !store.never.contains("yo:" + lower),
              let mask = map[lower] else { return nil }
        var chars = Array(core)
        for i in chars.indices where mask & (1 << UInt64(i)) != 0 {
            if chars[i] == "е" { chars[i] = "ё" } else if chars[i] == "Е" { chars[i] = "Ё" }
        }
        let fixed = String(chars)
        return fixed == core ? nil : pre + fixed + post
    }
}
