import SwiftUI

@MainActor
final class Library: ObservableObject {
  @Published var code = ""
  @Published var error = ""
  @Published var cloudMessage = ""
  @Published var connecting = false
  @Published var refreshing = false
  @Published var opening = false
  @Published var remote: Remote?
  @Published var videos: [Video] = []
  @Published var playback: Playback?
  private var connection: Task<Void, Never>?
  private var loading: Task<Void, Never>?

  func connect(_ address: String) {
    guard !connecting else { return }
    error = ""
    connecting = true
    connection = Task {
      defer {
        connecting = false
        code = ""
      }
      do {
        let mac = try await Remote.discover(address.trimmingCharacters(in: .whitespacesAndNewlines))
        for _ in 0..<76 {
          try Task.checkCancellation()
          let status: Pairing = try await mac.get("pair", post: true)
          if status.approved == true {
            try Credentials.save(mac.token, pin: mac.pin)
            remote = mac
            refresh()
            return
          }
          guard let nonce = status.nonce else { throw Message("Réponse inattendue du Mac.") }
          code = proof(pin: mac.pin, token: mac.token, nonce: nonce)
          try await Task.sleep(for: .milliseconds(1500))
        }
        error = "Le code a expiré. Sélectionne à nouveau le Mac."
      } catch {
        if !Task.isCancelled {
          self.error =
            (error as? Message)?.errorDescription
            ?? "Mac inaccessible. Vérifie le réseau local et le partage dans Rottent."
        }
      }
    }
  }

  func disconnect() {
    connection?.cancel()
    loading?.cancel()
    remote = nil
    error = ""
    videos = []
    cloudMessage = ""
    refreshing = false
  }

  func refresh() {
    guard let mac = remote, !refreshing else { return }
    refreshing = true
    error = ""
    cloudMessage = ""
    loading = Task {
      defer { if remote === mac { refreshing = false } }
      do {
        let page: Page = try await mac.get("local")
        try Task.checkCancellation()
        videos = page.videos
        guard page.cloud == true else { return }
        guard page.online == true else {
          cloudMessage = "R2 hors ligne. Ouvre une session réseau dans Rottent sur le Mac."
          return
        }
        var cursor: String? = "first"
        var locked = 0
        while let next = cursor {
          let part: Page = try await mac.get("cloud/" + next)
          try Task.checkCancellation()
          videos += part.videos
          locked += part.locked ?? 0
          cursor = part.next
        }
        if locked > 0 {
          cloudMessage = "Objets verrouillés (\(locked)). Vérifie la clé du bucket sur le Mac."
        }
      } catch {
        guard !Task.isCancelled else { return }
        self.error =
          (error as? Message)?.errorDescription
          ?? "Actualisation impossible. Vérifie le partage sur le Mac."
      }
    }
  }

  func play(_ video: Video) {
    guard let mac = remote, !opening else { return }
    error = ""
    opening = true
    Task {
      defer { opening = false }
      do {
        let info: StreamInfo = try await mac.get("open/" + video.id, post: true)
        guard remote === mac else {
          mac.close(info.session)
          return
        }
        playback = Playback(video, remote: mac, info: info)
      } catch {
        self.error = (error as? Message)?.errorDescription ?? "Impossible d’ouvrir cette vidéo."
      }
    }
  }
}
