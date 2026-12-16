// The time iOS gives the app after it leaves the screen: the connection to
// the Mac stays open for it, so a quick switch to another app doesn't
// reconnect (D-1797410369). iOS suspends the app once the time is up, and a
// suspended app can't answer the Mac, so the connection is closed first.

import UIKit

@MainActor
final class BackgroundHold {
    /// How long to stay. iOS promises no length; in the simulator it called
    /// time from 26 s on, so this ends well before, to close in order.
    static let length: DispatchTimeInterval = .seconds(20)
    /// What closing the connection gets, on its own thread, before iOS may
    /// suspend the app.
    static let closing: Duration = .milliseconds(500)

    private var task = UIBackgroundTaskIdentifier.invalid
    /// Strict, as iOS may put off a background app's other timers. It can
    /// still come late: `expire` is what iOS is sure to call.
    private var timer: DispatchSourceTimer?

    /// Ends the task once `over` has had `closing`.
    private var closingTask: Task<Void, Never>?

    var isHeld: Bool { task != .invalid }

    /// Asks iOS to keep the app running; `over` runs once, when the time is
    /// up, unless `end` comes first. False if iOS gives none.
    func begin(over: @escaping @MainActor () -> Void) -> Bool {
        end()
        task = UIApplication.shared.beginBackgroundTask(withName: "Mac connection") { [weak self] in
            // On the main thread, as the time runs out. The task must have
            // ended when this returns, or iOS ends the app.
            MainActor.assumeIsolated { self?.expire(over) }
        }
        guard isHeld else { return false }
        let t = DispatchSource.makeTimerSource(flags: .strict, queue: .main)
        t.schedule(deadline: .now() + Self.length, leeway: .milliseconds(100))
        t.setEventHandler { [weak self] in
            MainActor.assumeIsolated { self?.finish(over) }
        }
        t.activate()
        timer = t
        return true
    }

    /// The app is back, or nothing is left to keep open.
    func end() {
        stopTimer()
        closingTask?.cancel()
        closingTask = nil
        guard isHeld else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }

    private func finish(_ over: @MainActor () -> Void) {
        guard isHeld else { return }
        stopTimer()
        over()
        closingTask = Task { [weak self] in
            try? await Task.sleep(for: Self.closing)
            guard !Task.isCancelled else { return }
            self?.end()
        }
    }

    private func expire(_ over: @MainActor () -> Void) {
        guard isHeld else { return }
        // Already closing: only the task is left to end.
        if closingTask == nil { over() }
        end()
    }

    private func stopTimer() {
        timer?.cancel()
        timer = nil
    }
}
