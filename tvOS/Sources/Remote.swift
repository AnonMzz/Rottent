import CryptoKit
import Darwin
import Foundation
import Security

struct Video: Codable, Identifiable {
  let id, title, filename, format, source: String
  let quality: String?
  var progressKey: String { "position." + id }
  var position: Int { UserDefaults.standard.integer(forKey: progressKey) }
}

struct Page: Decodable {
  let videos: [Video]
  let next: String?
  let online, cloud: Bool?
  let locked: Int?
}

struct StreamInfo: Decodable {
  let session: String
  let size: UInt64
}

struct Pairing: Decodable {
  let nonce: String?
  let approved: Bool?
}

struct Hello: Decodable {
  let pin: String
  let version: Int
}

struct Message: LocalizedError {
  let errorDescription: String?
  init(_ text: String) { errorDescription = text }
}

func sha(_ data: Data) -> String {
  SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
}

func proof(pin: String, token: String, nonce: String) -> String {
  let hash = sha(Data(token.utf8))
  let prefix = SHA256.hash(data: Data("\(pin):\(hash):\(nonce)".utf8)).prefix(4)
  let number = prefix.reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
  return String(format: "%06u", number % 1_000_000)
}

// A discovery connection never carries a credential. The first approval
// compares both screens. Later requests require exactly that TLS certificate.
private final class Trust: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
  let expected: String?
  private let lock = NSLock()
  private var seen: String?
  var received: String? { lock.withLock { seen } }

  init(_ pin: String?) { expected = pin }

  func urlSession(
    _ session: URLSession, didReceive challenge: URLAuthenticationChallenge,
    completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void
  ) {
    guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust,
      let trust = challenge.protectionSpace.serverTrust,
      let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate],
      let cert = chain.first
    else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      return
    }
    let fingerprint = sha(SecCertificateCopyData(cert) as Data)
    guard expected == nil || expected == fingerprint else {
      completionHandler(.cancelAuthenticationChallenge, nil)
      return
    }
    lock.withLock { seen = fingerprint }
    completionHandler(.useCredential, URLCredential(trust: trust))
  }

  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) { completionHandler(nil) }
}

enum Credentials {
  static func query(_ pin: String) -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: "com.rottent.tv.pair",
      kSecAttrAccount as String: pin,
    ]
  }

  static func token(_ pin: String) -> String? {
    var query = query(pin)
    query[kSecReturnData as String] = true
    var item: CFTypeRef?
    guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess,
      let data = item as? Data
    else { return nil }
    return String(data: data, encoding: .utf8)
  }

  static func save(_ token: String, pin: String) throws {
    if self.token(pin) == token { return }
    var attrs = query(pin)
    attrs[kSecValueData as String] = Data(token.utf8)
    attrs[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
    guard SecItemAdd(attrs as CFDictionary, nil) == errSecSuccess else {
      throw Message("Impossible d’enregistrer le jumelage sur l’Apple TV.")
    }
  }
}

final class Remote: @unchecked Sendable {
  let address: String
  let token: String
  let pin: String
  private let session: URLSession

  static func isLAN(_ ip: String) -> Bool {
    var address = in_addr()
    guard inet_pton(AF_INET, ip, &address) == 1 else { return false }
    let n = UInt32(bigEndian: address.s_addr)
    return n >> 24 == 10 || n >> 20 == 0xac1 || n >> 16 == 0xc0a8 || n >> 16 == 0xa9fe
      || n == 0x7f00_0001
  }

  private static func makeSession(_ trust: Trust) -> URLSession {
    let config = URLSessionConfiguration.ephemeral
    config.urlCache = nil
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    config.waitsForConnectivity = false
    config.timeoutIntervalForResource = 195
    return URLSession(configuration: config, delegate: trust, delegateQueue: nil)
  }

  static func discover(_ address: String) async throws -> Remote {
    let bits = address.split(separator: ":", omittingEmptySubsequences: false)
    guard bits.count == 2, isLAN(String(bits[0])), let port = UInt16(bits[1]), port > 0,
      let url = URL(string: "https://\(address)/hello")
    else {
      throw Message(
        "Recopie l’adresse et le port affichés sur le Mac, par exemple 192.168.1.12:54321.")
    }
    let trust = Trust(nil)
    let session = makeSession(trust)
    defer { session.invalidateAndCancel() }
    let (data, _) = try await session.data(for: URLRequest(url: url, timeoutInterval: 8))
    let hello = try JSONDecoder().decode(Hello.self, from: data)
    guard hello.version == 1, hello.pin == trust.received else { throw Message("Mac non reconnu.") }
    return Remote(address: address, pin: hello.pin)
  }

  private init(address: String, pin: String) {
    self.address = address
    self.pin = pin
    token =
      Credentials.token(pin)
      ?? (UUID().uuidString + UUID().uuidString).replacingOccurrences(of: "-", with: "")
      .lowercased()
    session = Self.makeSession(Trust(pin))
  }

  deinit { session.invalidateAndCancel() }

  private func request(_ path: String, post: Bool = false) -> URLRequest {
    var req = URLRequest(url: URL(string: "https://\(address)/\(path)")!)
    req.httpMethod = post ? "POST" : "GET"
    req.timeoutInterval = path.hasPrefix("cloud/") ? 190 : (path == "pair" ? 9 : 48)
    req.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
    return req
  }

  func get<T: Decodable>(_ path: String, post: Bool = false) async throws -> T {
    let (data, response) = try await session.data(for: request(path, post: post))
    switch (response as? HTTPURLResponse)?.statusCode {
    case 200, 202: return try JSONDecoder().decode(T.self, from: data)
    case 401, 403:
      throw Message(
        "Accès refusé. Dans Rottent sur le Mac, oublie l’ancienne TV puis relance le partage.")
    case 409: throw Message("Une autre demande est en cours. Réessaie dans un instant.")
    case 503: throw Message("Ouvre une session réseau dans Rottent pour accéder au bucket.")
    case 502: throw Message("Lecture R2 impossible. Vérifie la connexion et la clé sur le Mac.")
    default: throw Message("Vidéo indisponible. Actualise la bibliothèque.")
    }
  }

  func read(_ id: String, offset: UInt64, completion: @escaping @Sendable (Data?) -> Void)
    -> URLSessionDataTask
  {
    session.dataTask(with: request("read/\(id)/\(offset)")) { data, response, error in
      guard error == nil, (response as? HTTPURLResponse)?.statusCode == 200,
        let data, !data.isEmpty, data.count <= 1 << 20
      else {
        completion(nil)
        return
      }
      completion(data)
    }
  }

  func close(_ id: String) {
    session.dataTask(with: request("close/" + id, post: true)) { [self] _, _, _ in
      withExtendedLifetime(self) {}
    }.resume()
  }
}
