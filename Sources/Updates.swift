// SPDX-License-Identifier: GPL-3.0-or-later
// Update check. Once a day (if "Проверять обновления" is on) Raskladka asks GitHub which
// release is the latest: it opens the "latest release" address and looks where it leads.
// That question is the only thing it ever sends, never text or keys. A newer release only
// shows in the menu with a link to its page: the app is not signed with an Apple
// certificate, so a replaced copy loses the Accessibility permission anyway, and installing
// stays with the user.
import AppKit

enum Updates {
    static let repo = "ALMAZY/raskladka"
    static let latestPage = URL(string: "https://github.com/ALMAZY/raskladka/releases/latest")!
    static let checkEvery: TimeInterval = 24 * 60 * 60

    struct Release: Equatable {
        let version: String
        let page: URL
    }

    /// This build's version (Info.plist; a release build takes it from the tag).
    static var current: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
    }

    /// The release behind the address `latestPage` led to; nil if it is not a release of
    /// `repo` (no release yet: GitHub then shows the list of releases).
    static func release(from url: String) -> Release? {
        let prefix = "https://github.com/\(repo)/releases/tag/"
        let s = url.trimmingCharacters(in: .whitespacesAndNewlines)
        guard s.hasPrefix(prefix) else { return nil }
        var tag = String(s.dropFirst(prefix.count))
        while tag.hasSuffix("/") { tag.removeLast() }
        let ok = tag.unicodeScalars.allSatisfy { $0.isASCII && (CharacterSet.alphanumerics.contains($0) || ".-_".unicodeScalars.contains($0)) }
        guard !tag.isEmpty, ok, let page = URL(string: s) else { return nil }
        let version = tag.hasPrefix("v") ? String(tag.dropFirst()) : tag
        guard parse(version) != nil else { return nil }
        return Release(version: version, page: page)
    }

    /// "1.2.3" -> [1, 2, 3]; a missing part counts as 0 ("1.2" = "1.2.0").
    static func parse(_ v: String) -> [Int]? {
        var s = v.trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("v") { s.removeFirst() }
        let parts = s.split(separator: ".", omittingEmptySubsequences: false)
        guard (1...3).contains(parts.count) else { return nil }
        var out: [Int] = []
        for p in parts {
            guard !p.isEmpty, p.allSatisfy({ $0.isASCII && $0.isNumber }), let n = Int(p) else { return nil }
            out.append(n)
        }
        while out.count < 3 { out.append(0) }
        return out
    }

    /// True if `latest` is a newer version than `current`.
    static func isNewer(_ latest: String, than current: String) -> Bool {
        guard let l = parse(latest), let c = parse(current) else { return false }
        return c.lexicographicallyPrecedes(l)
    }

    /// Asks GitHub; calls back on the main thread with the latest release if it is newer
    /// than this build. Only headers: the redirect says which release is the latest.
    static func check(_ done: @escaping (Result<Release?, Error>) -> Void) {
        var req = URLRequest(url: latestPage, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 60)
        req.httpMethod = "HEAD"
        req.setValue("Raskladka/\(current)", forHTTPHeaderField: "User-Agent")
        let session = URLSession(configuration: .ephemeral) // no cookies, nothing kept
        session.dataTask(with: req) { _, response, error in
            let result: Result<Release?, Error>
            if let error {
                result = .failure(error)
            } else if let http = response as? HTTPURLResponse, (200..<400).contains(http.statusCode), let url = http.url {
                let r = release(from: url.absoluteString)
                result = .success(r.flatMap { isNewer($0.version, than: current) ? $0 : nil })
            } else {
                result = .failure(URLError(.badServerResponse))
            }
            DispatchQueue.main.async { done(result) }
        }.resume()
        session.finishTasksAndInvalidate()
    }
}
