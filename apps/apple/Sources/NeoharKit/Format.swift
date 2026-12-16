// Text for the screens: the labels of states and times.

import Foundation

extension TaskState {
    /// The label of the state, as `nh tui` shows it.
    public var label: String {
        switch self {
        case .submitted: "Submitted"
        case .working: "Working"
        case .inputRequired: "Waits for you"
        case .completed: "Completed"
        case .failed: "Failed"
        case .canceled: "Canceled"
        case .rejected: "Rejected"
        case .other: "Unknown"
        }
    }

    /// The states that the task list can filter by, in the order of the sidebar.
    public static let filters: [TaskState] = [
        .inputRequired, .working, .submitted, .completed, .failed, .canceled, .rejected,
    ]
}

extension TaskItem {
    /// The label of the state with its reason, for example `Waits for you (permission)`.
    public var stateLabel: String {
        if state == .inputRequired, reason == "waiting_for_child" {
            return "Waits for a delegated task"
        }
        if state == .working, reason == "usage_limit" {
            return "Waits for the usage limit"
        }
        guard let reason, !reason.isEmpty, reason != "progress" else { return state.label }
        return "\(state.label) (\(reason.replacingOccurrences(of: "_", with: " ")))"
    }

    /// The time of the last change.
    public var updated: Date? { Time.parse(updatedAt) }
    public var created: Date? { Time.parse(createdAt) }
}

public enum Time {
    /// Reads an RFC 3339 time of the server, with or without fractions of a second.
    public static func parse(_ text: String) -> Date? {
        let full = ISO8601DateFormatter()
        full.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let date = full.date(from: text) { return date }
        let plain = ISO8601DateFormatter()
        plain.formatOptions = [.withInternetDateTime]
        return plain.date(from: text)
    }

    /// For example `5 min ago`.
    public static func relative(_ date: Date?, to now: Date = Date()) -> String {
        guard let date else { return "" }
        let formatter = RelativeDateTimeFormatter()
        formatter.unitsStyle = .abbreviated
        return formatter.localizedString(for: date, relativeTo: now)
    }
}
