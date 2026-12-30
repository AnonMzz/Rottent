import Darwin
import Foundation

final class Discovery: NSObject, ObservableObject, NetServiceBrowserDelegate, NetServiceDelegate {
  private let browser = NetServiceBrowser()
  private var services: [NetService] = []
  @Published var hosts: [String: String] = [:]
  override init() {
    super.init()
    browser.delegate = self
    browser.searchForServices(ofType: "_rottent._tcp.", inDomain: "local.")
  }
  func netServiceBrowser(
    _ browser: NetServiceBrowser, didFind service: NetService, moreComing: Bool
  ) {
    services.append(service)
    service.delegate = self
    service.resolve(withTimeout: 8)
  }
  func netServiceBrowser(
    _ browser: NetServiceBrowser, didRemove service: NetService, moreComing: Bool
  ) {
    services.removeAll { $0 == service }
    hosts.removeValue(forKey: service.name)
  }
  func netServiceDidResolveAddress(_ sender: NetService) {
    for data in sender.addresses ?? [] where data.count >= MemoryLayout<sockaddr_in>.size {
      let addr = data.withUnsafeBytes { $0.loadUnaligned(as: sockaddr_in.self) }
      guard addr.sin_family == AF_INET else { continue }
      let ip = String(cString: inet_ntoa(addr.sin_addr))
      if Remote.isLAN(ip) {
        hosts[sender.name] = "\(ip):\(sender.port)"
        break
      }
    }
  }
}
