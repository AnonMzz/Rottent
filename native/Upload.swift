import Darwin
import Foundation

// Only the desktop can authorize a destination. The guest supplies an opaque
// job number on virtio, never an address. TLS, SNI and certificate checking
// stay end-to-end between the S3 SDK and the storage provider.
final class UploadGate {
    private struct Message: Decodable {
        struct Task: Decodable {
            struct Config: Decodable { let endpoint: String }
            let action: String
            let config: Config?
        }
        let op, event: String?
        let request: UInt64?
        let finished: Bool?
        let task: Task?
    }

    private struct Target {
        let request: UInt64
        let host: String
        let port: UInt16
    }

    private let lock = NSLock()
    private var targets = [UInt64: Target]()
    var activityChanged: ((Int) -> Void)?

    var streamBudget: Int {
        lock.lock()
        defer { lock.unlock() }
        // Two concurrent multipart requests per job, plus room for retries.
        return 8 + 2 * targets.count
    }

    // A movie and a multipart upload can be active together. Pin each
    // connection to the endpoint supplied by the UI before starting its job.
    private func observe(_ data: Data, fromUI: Bool) {
        guard data.first == 123,
              let message = try? JSONDecoder().decode(Message.self, from: data),
              let request = message.request, request != 0 else { return }
        if fromUI && message.op == "cloud" &&
            (message.task?.action == "put" || message.task?.action == "video") {
            lock.lock()
            defer { lock.unlock() }
            targets.removeValue(forKey: request)
            guard let raw = message.task?.config?.endpoint,
                  let url = URLComponents(string: raw), url.scheme == "https",
                  url.user == nil, url.password == nil, url.query == nil, url.fragment == nil,
                  url.path == "" || url.path == "/",
                  var host = url.host, !host.isEmpty, !host.utf8.contains(0),
                  let port = UInt16(exactly: url.port ?? 443), port != 0 else { return }
            if host.hasPrefix("[") && host.hasSuffix("]") {
                host = String(host.dropFirst().dropLast())
            }
            targets[request] = Target(request: request, host: host, port: port)
            activityChanged?(targets.count)
        } else if !fromUI && message.event == "cloud" && message.finished == true {
            lock.lock()
            if targets.removeValue(forKey: request) != nil { activityChanged?(targets.count) }
            lock.unlock()
        }
    }

    func control(from source: Int32, to destination: Int32, fromUI: Bool) {
        let fd = dup(source)
        guard fd >= 0 else { return }
        guard let input = fdopen(fd, "r") else { close(fd); return }
        var line: UnsafeMutablePointer<CChar>?
        var capacity = 0
        defer { free(line); fclose(input) }
        while true {
            let count = getline(&line, &capacity, input)
            guard count > 0, let bytes = line else { return }
            autoreleasepool {
                observe(Data(bytesNoCopy: bytes, count: count, deallocator: .none), fromUI: fromUI)
            }
            guard writeAll(destination, bytes, count) else { return }
        }
    }

    private func endpoint(for request: UInt64) -> Target? {
        lock.lock()
        defer { lock.unlock() }
        return targets[request]
    }

    private func connect(_ destination: Target) -> Int32? {
        var hints = addrinfo()
        hints.ai_socktype = SOCK_STREAM
        hints.ai_protocol = IPPROTO_TCP
        hints.ai_flags = AI_ADDRCONFIG | AI_NUMERICSERV
        var results: UnsafeMutablePointer<addrinfo>?
        guard getaddrinfo(destination.host, String(destination.port), &hints, &results) == 0,
              let first = results else { return nil }
        defer { freeaddrinfo(first) }
        var current = results
        while let address = current?.pointee {
            current = address.ai_next
            guard endpoint(for: destination.request) != nil else { return nil }
            let fd = socket(address.ai_family, SOCK_STREAM, IPPROTO_TCP)
            guard fd >= 0 else { continue }
            let flags = fcntl(fd, F_GETFL)
            if flags >= 0 && fcntl(fd, F_SETFL, flags | O_NONBLOCK) == 0 {
                var ready = Darwin.connect(fd, address.ai_addr, address.ai_addrlen) == 0
                if !ready && errno == EINPROGRESS {
                    var pfd = pollfd(fd: fd, events: Int16(POLLOUT), revents: 0)
                    var error: Int32 = 0
                    var size = socklen_t(MemoryLayout<Int32>.size)
                    ready = poll(&pfd, 1, 5000) > 0 &&
                        getsockopt(fd, SOL_SOCKET, SO_ERROR, &error, &size) == 0 && error == 0
                }
                if ready && fcntl(fd, F_SETFL, flags) == 0 { return fd }
            }
            close(fd)
        }
        return nil
    }

    func relay(_ stream: Int32) {
        defer { shutdown(stream, SHUT_RDWR) }
        var request: UInt64 = 0
        guard readExact(stream, &request, 8, timeout: 5000),
              let destination = endpoint(for: UInt64(bigEndian: request)),
              let socket = connect(destination) else { return }
        defer { close(socket) }
        guard endpoint(for: destination.request) != nil else { return }
        let received = DispatchGroup()
        received.enter()
        Thread.detachNewThread {
            defer { received.leave() }
            copyBytes(socket, stream)
            shutdown(stream, SHUT_RDWR)
        }
        copyBytes(stream, socket)
        shutdown(socket, SHUT_RDWR)
        received.wait()
    }
}
