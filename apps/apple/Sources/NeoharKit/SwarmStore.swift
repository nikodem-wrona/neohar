// The state of an app: the nodes, the tasks and the open task, as the server gives them. It
// owns one `Swarm` (nh-apple), which keeps the connection, and reads again what the server says
// has changed. Shared by the Mac app and the later iPhone app.

import Foundation
import Observation

/// Where a task is: `<node>/<taskId>`.
public struct TaskKey: Hashable, Sendable, Codable {
    public let node: String
    public let taskId: String

    public init(node: String, taskId: String) {
        self.node = node
        self.taskId = taskId
    }

    /// The topic of the task in `changed`.
    public var topic: String { "task:\(node)/\(taskId)" }
}

extension TaskItem: Identifiable {
    public var id: TaskKey { TaskKey(node: node, taskId: taskId) }
}

extension SwarmNode: Identifiable {
    public var id: String { node }
}

@MainActor
@Observable
public final class SwarmStore {
    public private(set) var connected = false
    /// One line for the status bar: the last thing that happened.
    public private(set) var status = "Connecting…"
    public private(set) var serverVersion: String?
    public private(set) var nodes: [SwarmNode] = []
    /// Newest first, as the server sorts them.
    public private(set) var tasks: [TaskItem] = []
    /// The open task, read again on each change.
    public private(set) var detail: TaskInfo?
    public private(set) var config: SwarmConfig
    /// The cards that were read, by node.
    public private(set) var cards: [String: NodeCard] = [:]

    /// The task that the window shows. A change reads it from the server.
    public var openTask: TaskKey? {
        didSet {
            guard openTask != oldValue else { return }
            if openTask?.node != detail?.item.node || openTask?.taskId != detail?.item.taskId {
                detail = nil
            }
            reload(.detail)
        }
    }

    /// Gets the alerts: a task that waits for the person, or a task that ended.
    @ObservationIgnored public var onAlerts: (([TaskAlert]) -> Void)?

    @ObservationIgnored private var swarm: Swarm?
    @ObservationIgnored private var bridge: Bridge?
    @ObservationIgnored private var running: Set<Part> = []
    @ObservationIgnored private var again: Set<Part> = []

    enum Part: Hashable {
        case nodes, tasks, detail
    }

    public init(config: SwarmConfig) {
        self.config = config
        start()
    }

    /// The tasks that wait for an answer of the person (not the ones that wait for a child).
    public var waiting: [TaskItem] {
        tasks.filter { $0.state == .inputRequired && $0.reason != "waiting_for_child" }
    }

    /// Connects with a new config, for example from the settings.
    public func apply(_ config: SwarmConfig) {
        self.config = config
        swarm?.stop()
        swarm = nil
        connected = false
        start()
    }

    private func start() {
        let bridge = Bridge(store: self)
        self.bridge = bridge
        do {
            swarm = try Swarm(config: config, listener: bridge)
            status = "Connecting to \(config.server)…"
        } catch {
            status = SwarmStore.message(error)
        }
    }

    // MARK: Events of the swarm

    fileprivate func didConnect(_ version: String) {
        connected = true
        serverVersion = version
        status = "Connected to \(config.server)."
        reload(.nodes)
        reload(.tasks)
        reload(.detail)
    }

    fileprivate func didDisconnect(_ reason: String) {
        connected = false
        status = "Not connected: \(reason) Trying again."
    }

    fileprivate func didChange(_ topic: String) {
        switch topic {
        case "nodes": reload(.nodes)
        case "tasks": reload(.tasks)
        default:
            if topic == openTask?.topic { reload(.detail) }
        }
    }

    // MARK: Reads

    /// Reads everything again.
    public func reloadAll() {
        reload(.nodes)
        reload(.tasks)
        reload(.detail)
    }

    /// Reads one part. A change while a read runs gives one more read after it, not more.
    private func reload(_ part: Part) {
        guard let swarm, connected else { return }
        if running.contains(part) {
            again.insert(part)
            return
        }
        running.insert(part)
        Task {
            do {
                switch part {
                case .nodes:
                    nodes = try await swarm.nodes()
                case .tasks:
                    let list = try await swarm.tasks()
                    tasks = list.tasks
                    if !list.alerts.isEmpty { onAlerts?(list.alerts) }
                case .detail:
                    if let key = openTask {
                        let info = try await swarm.task(node: key.node, taskId: key.taskId)
                        if key == openTask { detail = info }
                    }
                }
            } catch {
                status = SwarmStore.message(error)
            }
            running.remove(part)
            if again.remove(part) != nil { reload(part) }
        }
    }

    /// The card of a node, read once and kept.
    public func card(_ node: String) async -> NodeCard? {
        if let card = cards[node] { return card }
        guard let swarm else { return nil }
        do {
            let card = try await swarm.nodeCard(node: node)
            cards[node] = card
            return card
        } catch {
            status = SwarmStore.message(error)
            return nil
        }
    }

    // MARK: Writes

    /// Makes a task and opens it. Throws with a message for the form.
    public func create(_ task: NewTask) async throws -> Created {
        guard let swarm else { throw SwarmError.NotConnected }
        let created = try await swarm.create(task: task)
        status = SwarmStore.message(created.delivery, done: "Sent to \(created.node).")
        openTask = TaskKey(node: created.node, taskId: created.taskId)
        reload(.tasks)
        return created
    }

    /// Answers a question. A number picks that option, as in `nh tui`.
    public func answer(_ key: TaskKey, question: TaskQuestion, text: String) async {
        let text = answerText(options: question.options, text: text)
        await write("Answered.") { swarm in
            try await swarm.answer(
                node: key.node, taskId: key.taskId, questionId: question.questionId, text: text)
        }
    }

    public func cancel(_ key: TaskKey) async {
        await write("Canceled.") { swarm in
            try await swarm.cancel(node: key.node, taskId: key.taskId)
        }
    }

    public func retry(_ key: TaskKey, text: String?) async {
        await write("Retried.") { swarm in
            try await swarm.retry(node: key.node, taskId: key.taskId, text: text)
        }
    }

    private func write(_ done: String, _ call: (Swarm) async throws -> Delivery) async {
        guard let swarm else {
            status = SwarmStore.message(SwarmError.NotConnected)
            return
        }
        do {
            status = SwarmStore.message(try await call(swarm), done: done)
        } catch {
            status = SwarmStore.message(error)
        }
    }

    // MARK: Text

    public static func message(_ delivery: Delivery, done: String) -> String {
        switch delivery {
        case .delivered: done
        case .queued: "Queued: the node does not answer now. The server sends it later."
        case .alreadyAnswered: "The question has an answer already."
        case .failed: "The node refused it."
        }
    }

    public static func message(_ error: Error) -> String {
        switch error {
        case SwarmError.NotConnected: "Not connected to the server."
        case let SwarmError.Refused(message): message
        case let SwarmError.Connection(message): "The connection broke: \(message)"
        default: error.localizedDescription
        }
    }
}

/// Takes the calls of the swarm (on a thread of the swarm) to the main actor.
private final class Bridge: Listener, @unchecked Sendable {
    weak var store: SwarmStore?

    @MainActor init(store: SwarmStore) {
        self.store = store
    }

    func connected(serverVersion: String) {
        Task { @MainActor [weak self] in self?.store?.didConnect(serverVersion) }
    }

    func disconnected(reason: String) {
        Task { @MainActor [weak self] in self?.store?.didDisconnect(reason) }
    }

    func changed(topic: String) {
        Task { @MainActor [weak self] in self?.store?.didChange(topic) }
    }
}
