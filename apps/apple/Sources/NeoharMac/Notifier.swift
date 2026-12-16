// Native notifications for a task that waits for the person or that ended. A question can be
// answered in the notification: type the answer (a number picks an option), or click Allow,
// Always allow or Deny for a permission request.

import AppKit
import NeoharKit
@preconcurrency import UserNotifications

@MainActor
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    private let store: SwarmStore
    private var started = false

    private enum Category {
        static let question = "question"
        static let permission = "permission"
        static let ended = "ended"
    }

    private enum Action {
        static let answer = "answer"
        static let allow = "allow"
        static let always = "always"
        static let deny = "deny"
    }

    init(store: SwarmStore) {
        self.store = store
    }

    /// Asks for the permission to notify, once, and sets the actions.
    func start() {
        guard !started else { return }
        started = true
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        let answer = UNTextInputNotificationAction(
            identifier: Action.answer, title: "Answer", options: [],
            textInputButtonTitle: "Send", textInputPlaceholder: "Your answer or an option number")
        center.setNotificationCategories([
            UNNotificationCategory(
                identifier: Category.question, actions: [answer], intentIdentifiers: []),
            UNNotificationCategory(
                identifier: Category.permission,
                actions: [
                    UNNotificationAction(identifier: Action.allow, title: "Allow"),
                    UNNotificationAction(identifier: Action.always, title: "Always allow"),
                    UNNotificationAction(
                        identifier: Action.deny, title: "Deny", options: [.destructive]),
                ],
                intentIdentifiers: []),
            UNNotificationCategory(identifier: Category.ended, actions: [], intentIdentifiers: []),
        ])
        center.requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
    }

    func post(_ alerts: [TaskAlert]) {
        for alert in alerts {
            let content = UNMutableNotificationContent()
            content.title = "neohar: \(alert.title)"
            content.sound = .default
            var info: [String: Any] = ["node": alert.node, "taskId": alert.taskId]
            if let question = alert.question {
                info["questionId"] = question.questionId
                info["options"] = question.options
                content.subtitle = alert.body
                var body = question.text
                if let permission = question.permission {
                    content.categoryIdentifier = Category.permission
                    if !permission.detail.isEmpty {
                        body += "\n\(permission.tool): \(permission.detail)"
                    }
                } else {
                    content.categoryIdentifier = Category.question
                    for (number, option) in question.options.enumerated() {
                        body += "\n\(number + 1). \(option)"
                    }
                }
                content.body = body
            } else {
                content.categoryIdentifier = Category.ended
                content.body = alert.body
            }
            content.userInfo = info
            let request = UNNotificationRequest(
                identifier: "\(alert.node)/\(alert.taskId)/\(alert.state)",
                content: content, trigger: nil)
            UNUserNotificationCenter.current().add(request)
        }
    }

    // MARK: UNUserNotificationCenterDelegate

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification,
        withCompletionHandler completionHandler:
            @escaping (UNNotificationPresentationOptions) -> Void
    ) {
        completionHandler([.banner, .sound, .list])
    }

    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
        withCompletionHandler completionHandler: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        let action = response.actionIdentifier
        let typed = (response as? UNTextInputNotificationResponse)?.userText
        guard let node = info["node"] as? String, let taskId = info["taskId"] as? String else {
            completionHandler()
            return
        }
        let questionId = info["questionId"] as? String
        let options = info["options"] as? [String] ?? []
        Task { @MainActor in
            await self.handle(
                action: action, key: TaskKey(node: node, taskId: taskId),
                questionId: questionId, options: options, typed: typed)
            completionHandler()
        }
    }

    private func handle(
        action: String, key: TaskKey, questionId: String?, options: [String], typed: String?
    ) async {
        let text: String? =
            switch action {
            case Action.answer: typed
            case Action.allow: "Allow"
            case Action.always: "Always allow"
            case Action.deny: "Deny"
            default: nil
            }
        guard let text, let questionId, !text.trimmingCharacters(in: .whitespaces).isEmpty else {
            // A click on the notification opens the task.
            NSApp.activate(ignoringOtherApps: true)
            store.openTask = key
            return
        }
        let question = TaskQuestion(
            questionId: questionId, text: "", options: options, askedAt: "", permission: nil)
        await store.answer(key, question: question, text: text)
    }
}
