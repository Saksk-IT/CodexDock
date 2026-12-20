import Foundation
import Network

// The registered browser redirect uses fixed ports. Route once by OAuth state,
// never by the currently focused window. Each helper checks its state again.
@MainActor
final class LoginCallbacks {
    static let shared = LoginCallbacks()
    private var routes = [ObjectIdentifier: (URL) -> Bool]()
    private var listening: Task<NWListener, Error>?
    private var connections = 0
    private let ports: [NWEndpoint.Port]

    init(ports: [NWEndpoint.Port] = [1455, 1457]) { self.ports = ports }

    func register(_ job: JobControl, accept: @escaping (URL) -> Bool) async throws -> UInt16 {
        let key = ObjectIdentifier(job)
        routes[key] = accept
        if listening == nil { listening = Task { try await bind() } }
        do {
            guard let listener = try await listening?.value, let port = listener.port,
                  routes[key] != nil, listener.state == .ready else { throw CancellationError() }
            return port.rawValue
        } catch {
            remove(job)
            throw error
        }
    }

    func remove(_ job: JobControl) {
        guard routes.removeValue(forKey: ObjectIdentifier(job)) != nil, routes.isEmpty else { return }
        let previous = listening
        listening = nil
        previous?.cancel()
        Task { (try? await previous?.value)?.cancel() }
    }

    private func bind() async throws -> NWListener {
        for port in ports {
            try Task.checkCancellation()
            let parameters = NWParameters.tcp
            parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: port)
            parameters.requiredInterfaceType = .loopback
            guard let listener = try? NWListener(using: parameters) else { continue }
            listener.newConnectionHandler = { [weak self, weak listener] connection in
                DispatchQueue.main.async { [weak self, weak listener] in
                    guard let self, self.connections < 24 else { connection.cancel(); return }
                    self.connections += 1
                    connection.start(queue: .main)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 5) { connection.cancel() }
                    self.read(connection, port: listener?.port?.rawValue ?? port.rawValue)
                }
            }
            let ready = await withCheckedContinuation { continuation in
                listener.stateUpdateHandler = { state in
                    switch state {
                    case .ready, .failed, .waiting, .cancelled:
                        listener.stateUpdateHandler = nil
                        continuation.resume(returning: state == .ready)
                    default: break
                    }
                }
                listener.start(queue: .main)
            }
            if ready { return listener }
            listener.cancel()
        }
        throw LaunchError(message: "本机授权端口 1455 和 1457 均不可用，请结束其他应用的登录后重试。")
    }

    private func read(_ connection: NWConnection, port: UInt16, bytes: Data = Data()) {
        let limit = 24 * 1024
        connection.receive(minimumIncompleteLength: 1, maximumLength: limit - bytes.count) { [weak self] part, _, done, error in
            DispatchQueue.main.async { [weak self] in
                guard let self else { connection.cancel(); return }
                let data = bytes + (part ?? Data())
                if data.range(of: Data("\r\n\r\n".utf8)) == nil, data.count < limit, error == nil, !done {
                    self.read(connection, port: port, bytes: data)
                    return
                }
                self.connections -= 1
                let ok = Self.request(data, port: port).map { url in
                    Array(self.routes.values).contains { $0(url) }
                } ?? false
                let status = ok ? "200 OK" : "400 Bad Request"
                let text = ok ? "已收到回调，请返回 CodexDock 核对结果。可以关闭此页。" : "回调无效或已过期，请返回对应授权窗口。"
                let response = "HTTP/1.1 \(status)\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\nContent-Length: \(text.utf8.count)\r\n\r\n\(text)"
                connection.send(content: Data(response.utf8), completion: .contentProcessed { _ in connection.cancel() })
            }
        }
    }

    static func request(_ data: Data, port: UInt16) -> URL? {
        guard let header = String(data: data, encoding: .utf8), header.hasSuffix("\r\n\r\n") else { return nil }
        let lines = header.components(separatedBy: "\r\n")
        let first = lines[0].components(separatedBy: " ")
        let host = "127.0.0.1:\(port)"
        let hosts = lines.dropFirst().filter { $0.lowercased().hasPrefix("host:") }
        guard first.count == 3, first[0] == "GET", first[2] == "HTTP/1.1",
              first[1].hasPrefix("/auth/callback?"), hosts.count == 1,
              hosts[0].dropFirst(5).trimmingCharacters(in: .whitespaces) == host else { return nil }
        return URL(string: "http://" + host + first[1], encodingInvalidCharacters: false)
    }
}
