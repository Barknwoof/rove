import Foundation

@testable import Rove

/// Spike S1, the Swift half: how long a page of 200 rows and an event take until Swift has them.
///
/// `crates/ffi/examples/page_bench.rs` makes the library and measures the Rust half. The Kotlin half measures the same.
/// Each line of the result is one row of a Markdown table, in microseconds.
struct PageBench {
    private static let page = 200
    private static let samples = 300
    private static let warmUp = 100
    private static let batch = 100

    let directory: String

    func run() async throws -> [String] {
        let arrivals = Arrivals()
        let paths = AppPaths(data: directory, cache: directory, downloads: directory, logs: directory)
        let core = try await RoveCore.open(paths: paths, secrets: nil, listener: arrivals)
        var lines = [calls(core), try await events(core, arrivals)]
        for (name, kind) in [
            ("Tracks by title", ViewKind.tracks(order: .title)),
            ("Tracks by date", .tracks(order: .recentlyAdded)),
            ("Albums by artist", .albums(order: .artist)),
            ("Artists", .artists),
        ] {
            lines.append(try await pages(core, name, kind))
        }
        try await core.shutdown()
        return lines
    }

    /// The cheapest call there is, which shows what crossing the border costs.
    private func calls(_ core: RoveCore) -> String {
        for _ in 0..<Self.warmUp { _ = core.cancel(op: 0) }
        let times = (0..<Self.samples).map { _ in
            let start = ContinuousClock.now
            for _ in 0..<Self.batch { _ = core.cancel(op: 0) }
            return (ContinuousClock.now - start) / Self.batch
        }
        return row("Empty call, average of \(Self.batch)", times)
    }

    /// From the call that starts an operation until its last event is here. The operation fails at once, because the
    /// source does not exist, so nearly all of it is the way there and back.
    private func events(_ core: RoveCore, _ arrivals: Arrivals) async throws -> String {
        var times: [Duration] = []
        for _ in 0..<(Self.warmUp + Self.samples) {
            let op = core.newOperation()
            let start = ContinuousClock.now
            do {
                _ = try await core.checkSource(op: op, sourceId: "no-such-source")
                throw BenchFailure.unexpected
            } catch CoreError.NotFound {
                times.append(try await arrivals.end(of: op) - start)
            }
        }
        return row("Operation until its event", Array(times.dropFirst(Self.warmUp)))
    }

    private func pages(_ core: RoveCore, _ name: String, _ kind: ViewKind) async throws -> String {
        let view = try await core.openView(kind: kind)
        let last = Int(view.total) - Self.page
        guard last > 0 else { throw BenchFailure.libraryTooSmall }
        var times: [Duration] = []
        let count = Self.warmUp + Self.samples
        for sample in 0..<count {
            // From the first page to the last in even steps.
            let offset = UInt32(last * sample / (count - 1))
            let start = ContinuousClock.now
            let answer = try await core.page(
                view: view.id, version: view.version, offset: offset, limit: UInt32(Self.page))
            times.append(ContinuousClock.now - start)
            guard case .page(_, _, _, let rows) = answer, size(rows) == Self.page else {
                throw BenchFailure.unexpected
            }
        }
        core.closeView(view: view.id)
        return row("\(name), \(Self.page) of \(view.total) rows", Array(times.dropFirst(Self.warmUp)))
    }

    private func size(_ rows: ViewRows) -> Int {
        switch rows {
        case .tracks(let rows): rows.count
        case .albums(let rows): rows.count
        case .artists(let rows): rows.count
        case .playlists(let rows): rows.count
        }
    }

    private func row(_ name: String, _ times: [Duration]) -> String {
        let sorted = times.sorted()
        let cells = [50, 95, 100].map { percent in
            let time = sorted[(sorted.count - 1) * percent / 100] / Duration.microseconds(1)
            return String(format: "%.1f", time)
        }
        return "| \(name) | \(cells.joined(separator: " | ")) |"
    }
}

enum BenchFailure: Error {
    case unexpected
    case libraryTooSmall
    case eventMissing
}

/// Notes when the end of each operation arrives.
private final class Arrivals: CoreEventListener, @unchecked Sendable {
    private let lock = NSLock()
    private var ends: [UInt64: ContinuousClock.Instant] = [:]

    func onEvent(event: CoreEvent) {
        let now = ContinuousClock.now
        guard case .operationFinished(let op, _) = event else { return }
        lock.withLock { ends[op] = now }
    }

    /// The answer of a call can be here before its event, so this may have to wait. The time was taken on arrival.
    func end(of op: UInt64) async throws -> ContinuousClock.Instant {
        for _ in 0..<10_000 {
            if let time = lock.withLock({ ends.removeValue(forKey: op) }) { return time }
            try await Task.sleep(for: .milliseconds(1))
        }
        throw BenchFailure.eventMissing
    }
}
