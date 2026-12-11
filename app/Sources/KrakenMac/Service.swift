import Foundation

/// The control socket protocol this app speaks (the daemon's `ipc::PROTOCOL`).
let supportedProtocol = 1

enum ServiceError: LocalizedError, Equatable {
    case notRunning
    case protocolMismatch(service: Int)
    case failed(String)

    var errorDescription: String? {
        switch self {
        case .notRunning:
            return "The kraken-mac service is not running."
        case .protocolMismatch(let service):
            return "The service speaks protocol \(service), this app \(supportedProtocol). Install matching versions."
        case .failed(let message):
            return message
        }
    }
}

/// Client for the daemon's control socket: one JSON request per connection.
enum Service {
    static var socketPath: String {
        ProcessInfo.processInfo.environment["KRAKEN_MAC_SOCKET"] ?? "/var/run/kraken-mac.sock"
    }

    static func status() throws -> (Status, String?) {
        let (body, header): (StatusBody, Header) = try send(Request(cmd: "status"))
        return (body.status, header.version)
    }

    static func config() throws -> Config {
        let (body, _): (ConfigBody, Header) = try send(Request(cmd: "get_config"))
        return body.config
    }

    static func defaults() throws -> Config {
        do {
            let (body, _): (ConfigBody, Header) = try send(Request(cmd: "get_defaults"))
            return body.config
        } catch ServiceError.failed(let message) where message.contains("unknown variant") {
            throw ServiceError.failed(
                "This needs a newer service: run sudo ./target/release/kraken-mac install.")
        }
    }

    static func setConfig(_ config: Config) throws {
        let _: (Empty, Header) = try send(Request(cmd: "set_config", config: config))
    }

    static func setLcd(brightness: Int? = nil, orientation: Int? = nil) throws {
        let _: (Empty, Header) = try send(
            Request(cmd: "lcd", brightness: brightness, orientation: orientation))
    }

    // MARK: - Wire format

    private struct Request: Encodable {
        let cmd: String
        var config: Config?
        var brightness: Int?
        var orientation: Int?
    }

    private struct Header: Decodable {
        let ok: Bool
        let `protocol`: Int?
        let version: String?
        let error: String?
    }

    private struct StatusBody: Decodable { let status: Status }
    private struct ConfigBody: Decodable { let config: Config }
    private struct Empty: Decodable {}

    private static func send<T: Decodable>(_ request: Request) throws -> (T, Header) {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let response = try roundTrip(try encoder.encode(request))
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        guard let header = try? decoder.decode(Header.self, from: response) else {
            throw ServiceError.failed("Unexpected answer from the service.")
        }
        if let p = header.protocol, p != supportedProtocol {
            throw ServiceError.protocolMismatch(service: p)
        }
        guard header.ok else {
            throw ServiceError.failed(header.error ?? "The service refused the request.")
        }
        do {
            return (try decoder.decode(T.self, from: response), header)
        } catch {
            throw ServiceError.failed("Could not read the service's answer: \(error)")
        }
    }

    private static func roundTrip(_ payload: Data) throws -> Data {
        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else { throw ServiceError.notRunning }
        defer { close(fd) }

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let path = Array(socketPath.utf8CString)
        guard path.count <= MemoryLayout.size(ofValue: addr.sun_path) else {
            throw ServiceError.failed("Socket path too long.")
        }
        withUnsafeMutableBytes(of: &addr.sun_path) { dst in
            path.withUnsafeBytes { dst.copyMemory(from: $0) }
        }
        let connected = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard connected == 0 else { throw ServiceError.notRunning }

        // The service may take a few seconds to apply a change.
        var timeout = timeval(tv_sec: 15, tv_usec: 0)
        let tvSize = socklen_t(MemoryLayout<timeval>.size)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, tvSize)
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, tvSize)
        var one: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, socklen_t(MemoryLayout<Int32>.size))

        var out = payload
        out.append(0x0A)
        try out.withUnsafeBytes { (buf: UnsafeRawBufferPointer) in
            var offset = 0
            while offset < buf.count {
                let n = write(fd, buf.baseAddress! + offset, buf.count - offset)
                guard n > 0 else { throw ServiceError.failed("Could not send the request.") }
                offset += n
            }
        }

        var response = Data()
        var chunk = [UInt8](repeating: 0, count: 4096)
        while !response.contains(0x0A) {
            let n = read(fd, &chunk, chunk.count)
            if n <= 0 { break }
            response.append(contentsOf: chunk[0..<n])
        }
        guard !response.isEmpty else { throw ServiceError.failed("No answer from the service.") }
        return response
    }
}
