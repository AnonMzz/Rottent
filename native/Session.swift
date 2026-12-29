// One ephemeral guest per connection. There is deliberately no network device.
// Port 4100 carries the UI protocol, 4101 the pinned OpenVPN transport and
// 4102 only TLS for S3 upload and video sessions authorized by the desktop.
import Darwin
import Foundation
import Virtualization

private func fail(_ reason: String) -> Never {
    let line = "{\"event\":\"fatal\",\"reason\":\"" + reason + "\"}\n"
    FileHandle.standardOutput.write(Data(line.utf8))
    exit(1)
}

func readExact(_ fd: Int32, _ dst: UnsafeMutableRawPointer, _ count: Int, timeout: Int32? = nil) -> Bool {
    var offset = 0
    while offset < count {
        if let timeout {
            var wait = pollfd(fd: fd, events: Int16(POLLIN), revents: 0)
            guard poll(&wait, 1, timeout) > 0 else { return false }
        }
        let n = Darwin.read(fd, dst.advanced(by: offset), count - offset)
        if n < 0 && errno == EINTR { continue }
        if n <= 0 { return false }
        offset += n
    }
    return true
}

func writeAll(_ fd: Int32, _ src: UnsafeRawPointer, _ count: Int) -> Bool {
    var offset = 0
    while offset < count {
        let n = Darwin.write(fd, src.advanced(by: offset), count - offset)
        if n < 0 && errno == EINTR { continue }
        if n <= 0 { return false }
        offset += n
    }
    return true
}

enum Flow { case stream, fromUDP, toUDP }

func copyBytes(_ source: Int32, _ destination: Int32, _ mode: Flow = .stream) {
    let buffer = UnsafeMutableRawPointer.allocate(byteCount: 65536, alignment: 8)
    defer { buffer.deallocate() }
    while true {
        if mode == .toUDP {
            var length: UInt16 = 0
            guard readExact(source, &length, 2) else { break }
            let n = Int(UInt16(bigEndian: length))
            guard n > 0, n <= 65507, readExact(source, buffer, n),
                  Darwin.write(destination, buffer, n) == n else { break }
        } else {
            let n = Darwin.read(source, buffer, 65536)
            if n < 0 && errno == EINTR { continue }
            if mode == .fromUDP && n == 0 { continue }
            if n <= 0 { break }
            if mode == .fromUDP {
                var length = UInt16(n).bigEndian
                guard writeAll(destination, &length, 2) else { break }
            }
            guard writeAll(destination, buffer, n) else { break }
        }
    }
}

private func startTransport(_ stream: Int32, address: String, port: UInt16, udp: Bool) {
    var endpoint = sockaddr_in()
    endpoint.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
    endpoint.sin_family = sa_family_t(AF_INET)
    endpoint.sin_port = port.bigEndian
    guard inet_pton(AF_INET, address, &endpoint.sin_addr) == 1, port > 0 else { fail("profile") }
    let fd = socket(AF_INET, udp ? SOCK_DGRAM : SOCK_STREAM, 0)
    guard fd >= 0 else { fail("openvpn") }
    let rc = withUnsafePointer(to: &endpoint) { p in
        p.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
        }
    }
    guard rc == 0 else { fail("openvpn") }
    DispatchQueue.global().async {
        copyBytes(fd, stream, udp ? .fromUDP : .stream)
        shutdown(stream, SHUT_RDWR)
    }
    copyBytes(stream, fd, udp ? .toUDP : .stream)
    shutdown(fd, SHUT_RDWR)
    shutdown(stream, SHUT_RDWR)
}

final class Session: NSObject, VZVirtualMachineDelegate, VZVirtioSocketListenerDelegate {
    private let uploads = UploadGate()
    private var streams = [Int32: VZVirtioSocketConnection]()
    private let vm: VZVirtualMachine
    private var connections = [UInt32: VZVirtioSocketConnection]()
    private var listeners = [VZVirtioSocketListener]()
    private let address: String
    private let port: UInt16
    private let udp: Bool

    init(_ args: [String]) throws {
        guard args.count >= 7, let port = UInt16(args[5]), ["tcp", "udp"].contains(args[6]) else {
            fail("profile")
        }
        address = args[4]
        self.port = port
        udp = args[6] == "udp"
        let config = VZVirtualMachineConfiguration()
        let boot = VZLinuxBootLoader(kernelURL: URL(fileURLWithPath: args[1]))
        boot.initialRamdiskURL = URL(fileURLWithPath: args[2])
        boot.commandLine = "console=hvc0 panic=-1 quiet loglevel=3"
        config.bootLoader = boot
        config.cpuCount = 2
        // Size the guest for a burst of transfers, then give unused memory
        // back to macOS as the queue drains. All sizes are in whole MiB.
        let mib: UInt64 = 1024 * 1024
        let ceiling = min(ProcessInfo.processInfo.physicalMemory / mib / 3, 16 * 1024)
        config.memorySize = max(512, ceiling) * mib
        config.memoryBalloonDevices = [VZVirtioTraditionalMemoryBalloonDeviceConfiguration()]
        config.entropyDevices = [VZVirtioEntropyDeviceConfiguration()]
        config.socketDevices = [VZVirtioSocketDeviceConfiguration()]
        config.networkDevices = []
        let fs = VZVirtioFileSystemDeviceConfiguration(tag: "downloads")
        let roots = ([args[3]] + args.dropFirst(7)).map {
            VZSharedDirectory(url: URL(fileURLWithPath: $0, isDirectory: true), readOnly: false)
        }
        if roots.count == 1 {
            fs.share = VZSingleDirectoryShare(directory: roots[0])
        } else {
            let shares = Dictionary(uniqueKeysWithValues: roots.enumerated().map { (String($0.offset), $0.element) })
            fs.share = VZMultipleDirectoryShare(directories: shares)
        }
        config.directorySharingDevices = [fs]
        #if LOCAL_TEST
        let debug = VZVirtioConsoleDeviceSerialPortConfiguration()
        debug.attachment = VZFileHandleSerialPortAttachment(
            fileHandleForReading: nil, fileHandleForWriting: FileHandle.standardError)
        config.serialPorts = [debug]
        #endif
        try config.validate()
        vm = VZVirtualMachine(configuration: config)
        super.init()
        vm.delegate = self
        if let balloon = vm.memoryBalloonDevices.first as? VZVirtioTraditionalMemoryBalloonDevice {
            let capacity = config.memorySize
            // Linux also maintains page descriptors for the whole address space.
            let base = 512 + capacity / mib / 32
            uploads.activityChanged = { count in
                DispatchQueue.main.async {
                    balloon.targetVirtualMachineMemorySize = min(capacity, (base + UInt64(count) * 160) * mib)
                }
            }
        }
    }

    func run() {
        guard let device = vm.socketDevices.first as? VZVirtioSocketDevice else { fail("setup") }
        for port: UInt32 in [4100, 4101, 4102] {
            let listener = VZVirtioSocketListener()
            listener.delegate = self
            listeners.append(listener)
            device.setSocketListener(listener, forPort: port)
        }
        vm.start { [self] result in
            if case let .failure(error) = result {
                fputs(error.localizedDescription + "\n", stderr)
                fail("virtualization")
            }
            uploads.activityChanged?(0)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 20) { [self] in
            if connections[4100] == nil { fail("setup") }
        }
    }

    func listener(_ listener: VZVirtioSocketListener, shouldAcceptNewConnection connection: VZVirtioSocketConnection,
                  from socketDevice: VZVirtioSocketDevice) -> Bool {
        let channel = connection.destinationPort
        if channel == 4102 {
            guard streams.count < uploads.streamBudget else { return false }
        } else {
            guard connections[channel] == nil, channel == 4100 || channel == 4101 else { return false }
        }
        let fd = connection.fileDescriptor
        let flags = fcntl(fd, F_GETFL)
        guard flags >= 0, fcntl(fd, F_SETFL, flags & ~O_NONBLOCK) == 0 else { fail("setup") }
        if channel == 4102 {
            streams[fd] = connection
            // Blocking relays must not exhaust the shared queue used for
            // control traffic when many uploads run at the same time.
            Thread.detachNewThread { [self] in
                uploads.relay(fd)
                DispatchQueue.main.async { self.streams.removeValue(forKey: fd) }
            }
            return true
        }
        connections[channel] = connection
        let uploads = self.uploads
        if channel == 4100 {
            DispatchQueue.global().async {
                uploads.control(from: STDIN_FILENO, to: fd, fromUI: true)
                shutdown(fd, SHUT_WR)
                // Never leave an orphan guest running after the GUI has gone.
                DispatchQueue.main.asyncAfter(deadline: .now() + 2) { exit(0) }
            }
            DispatchQueue.global().async {
                uploads.control(from: fd, to: STDOUT_FILENO, fromUI: false)
                exit(0)
            }
        } else {
            DispatchQueue.global().async { [address, port, udp] in
                startTransport(fd, address: address, port: port, udp: udp)
            }
        }
        return true
    }

    func guestDidStop(_ virtualMachine: VZVirtualMachine) { exit(0) }
    func virtualMachine(_ virtualMachine: VZVirtualMachine, didStopWithError error: Error) { fail("setup") }
}

@main private enum Launcher {
    static func main() {
        signal(SIGPIPE, SIG_IGN)
        guard VZVirtualMachine.isSupported else { fail("virtualization") }
        do {
            let session = try Session(CommandLine.arguments)
            session.run()
            withExtendedLifetime(session) { dispatchMain() }
        } catch {
            fputs(error.localizedDescription + "\n", stderr)
            fail("virtualization")
        }
    }
}
