// The Rust core's calls that block (connecting, pairing) run on a
// dispatch queue, never on the main thread or Swift's cooperative pool.

import Foundation

enum Background {
    static func run<T: Sendable>(_ work: @escaping @Sendable () throws -> T) async -> Result<T, Error> {
        await withCheckedContinuation { done in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(returning: Result { try work() })
            }
        }
    }
}

/// Runs `work` on the main thread, in order with everything else queued
/// there: the core's callbacks arrive on its threads, one after another,
/// and must reach the model in that order.
func onMain(_ work: @escaping @MainActor @Sendable () -> Void) {
    DispatchQueue.main.async { MainActor.assumeIsolated(work) }
}
