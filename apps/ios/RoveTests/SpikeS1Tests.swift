import XCTest

final class SpikeS1Tests: XCTestCase {
    /// Prints the measurements, which CI puts into its summary. `ROVE_BENCH_DIR` holds a library that
    /// `crates/ffi/examples/page_bench.rs` made. A simulator can read it from the disk of the Mac.
    func testMeasurePagesAndEvents() async throws {
        guard let seeded = ProcessInfo.processInfo.environment["ROVE_BENCH_DIR"] else {
            throw XCTSkip("ROVE_BENCH_DIR is not set")
        }
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.copyItem(
            at: URL(filePath: seeded).appending(path: "rove.db"), to: folder.appending(path: "rove.db"))
        for line in try await PageBench(directory: folder.path).run() {
            print("ROVE-BENCH \(line)")
        }
    }
}
