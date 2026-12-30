import AVFoundation
import SwiftUI
import TVVLCKit

// The decoder owns the blocking calls. Neither a pause nor a scrub buffers
// the whole file, and dismissing the video interrupts any outstanding read.
private final class Block: @unchecked Sendable {
  let ready = DispatchSemaphore(value: 0)
  var data: Data?
}

final class MediaReader: NSObject, TVReader, @unchecked Sendable {
  let remote: Remote
  let info: StreamInfo
  private let lock = NSLock()
  private let serial = NSLock()
  private var request: URLSessionDataTask?
  private var closed = false
  private var cached = Data()
  private var start: UInt64 = 0

  init(_ remote: Remote, _ info: StreamInfo) {
    self.remote = remote
    self.info = info
  }

  func byteCount() -> UInt64 { info.size }

  func read(at offset: UInt64, into buffer: UnsafeMutablePointer<UInt8>, limit: UInt) -> Int {
    serial.lock()
    defer { serial.unlock() }
    guard !lock.withLock({ closed }) else { return -1 }
    guard offset < info.size, limit > 0 else { return 0 }
    if offset < start || offset - start >= cached.count {
      let block = Block()
      let task = remote.read(info.session, offset: offset) { data in
        block.data = data
        block.ready.signal()
      }
      lock.lock()
      guard !closed else {
        lock.unlock()
        return -1
      }
      request = task
      task.resume()
      lock.unlock()
      guard block.ready.wait(timeout: .now() + 50) == .success, let data = block.data,
        data.count <= info.size - offset
      else {
        task.cancel()
        return -1
      }
      cached = data
      start = offset
    }
    let index = Int(offset - start)
    let count = min(Int(limit), cached.count - index)
    cached.copyBytes(to: buffer, from: index..<(index + count))
    return count
  }

  func close() {
    lock.lock()
    guard !closed else {
      lock.unlock()
      return
    }
    closed = true
    request?.cancel()
    lock.unlock()
    remote.close(info.session)
  }
}

final class Playback: ObservableObject, Identifiable {
  let video: Video
  let reader: MediaReader
  let player = VLCMediaPlayer()
  let surface = UIView()
  @Published var time = 0
  @Published var duration = 0
  @Published var paused = false
  @Published var ready = false
  @Published var ended = false
  @Published var failed = false
  @Published var controls = true
  private var lastAction = Date()
  private var start = Date()
  private var resume: Int
  private var stopped = false
  private var seekTarget: Int?
  private var seekStart = Date()

  init(_ video: Video, remote: Remote, info: StreamInfo) {
    self.video = video
    self.reader = MediaReader(remote, info)
    resume = video.position
    surface.backgroundColor = .black
  }

  func begin() {
    guard player.media == nil, !stopped else { return }
    let audio = AVAudioSession.sharedInstance()
    try? audio.setCategory(.playback, mode: .moviePlayback)
    try? audio.setActive(true)
    guard let media = TVMedia(reader) else {
      failed = true
      return
    }
    player.drawable = surface
    player.media = media
    start = Date()
    player.play()
  }

  func tick() {
    if stopped || ended || failed { return }
    if player.state == .error {
      failed = true
      return
    }
    if player.state == .ended {
      ended = true
      UserDefaults.standard.removeObject(forKey: video.progressKey)
      return
    }
    var now = max(0, Int(player.time.intValue))
    // libVLC can keep reporting the old time until playback resumes.
    if let target = seekTarget {
      if paused || (Date().timeIntervalSince(seekStart) < 3 && abs(now - target) > 1800) {
        now = target
      } else {
        seekTarget = nil
      }
    }
    let length = max(0, Int(player.media?.length.intValue ?? 0))
    if length > 0 { duration = length }
    if !ready && (now > 0 || player.isPlaying) {
      ready = true
      show()
    }
    if !ready && Date().timeIntervalSince(start) > 50 { failed = true }
    if ready && duration > 0 && resume > 0 && player.isSeekable {
      if resume < duration - 5000 {
        player.time = VLCTime(int: Int32(clamping: resume))
        seekTarget = resume
        seekStart = Date()
        now = resume
      }
      resume = 0
    }
    if time / 5000 != now / 5000 && now > 5000 && resume == 0 { remember(now) }
    time = now
    if !paused && ready && Date().timeIntervalSince(lastAction) > 5 { controls = false }
  }

  func remember(_ now: Int) {
    UserDefaults.standard.set(
      duration > 0 && now > duration - 5000 ? 0 : now, forKey: video.progressKey)
  }

  func show() {
    controls = true
    lastAction = Date()
  }
  func toggle() {
    show()
    guard ready else { return }
    if paused {
      seekStart = Date()
      player.play()
    } else {
      player.pause()
    }
    paused.toggle()
  }
  func seek(_ delta: Int) {
    show()
    let next = max(0, min(time + delta, duration > 0 ? duration - 500 : Int(Int32.max)))
    player.time = VLCTime(int: Int32(clamping: next))
    seekTarget = next
    seekStart = Date()
    time = next
  }

  func stop() {
    guard !stopped else { return }
    stopped = true
    if ready && !ended && !failed && resume == 0 { remember(time) }
    reader.close()
    player.stop()
    player.drawable = nil
    player.media = nil
    try? AVAudioSession.sharedInstance().setActive(false)
  }
}

private struct Screen: UIViewRepresentable {
  let surface: UIView
  func makeUIView(context: Context) -> UIView { surface }
  func updateUIView(_ uiView: UIView, context: Context) {}
}

func clock(_ ms: Int) -> String {
  let n = ms / 1000
  return n >= 3600
    ? String(format: "%d:%02d:%02d", n / 3600, n / 60 % 60, n % 60)
    : String(format: "%d:%02d", n / 60, n % 60)
}

struct PlayerView: View {
  @ObservedObject var model: Playback
  @Environment(\.dismiss) var dismiss
  @State private var tracks = false
  @FocusState private var focused: Bool
  @FocusState private var trackFocus: Bool
  @Environment(\.scenePhase) private var phase

  var body: some View {
    ZStack {
      Color.black
      Screen(surface: model.surface)
      if model.failed {
        VStack(spacing: 26) {
          Image(systemName: "exclamationmark.triangle").font(.largeTitle)
          Text("Lecture interrompue").font(.title2.bold())
          Text("Vérifie que Rottent est ouvert et que la vidéo est accessible sur le Mac.")
          Button("Retour à la bibliothèque") { dismiss() }
        }
      } else if tracks {
        trackPanel
      } else if !model.ready {
        ProgressView("Ouverture de la vidéo…")
      } else if model.controls {
        VStack(alignment: .leading, spacing: 20) {
          Spacer()
          Text(model.video.title).font(.title2.bold()).lineLimit(1)
          ProgressView(value: Double(model.time), total: Double(max(1, model.duration, model.time)))
            .tint(Color(red: 0.66, green: 0.56, blue: 1))
          HStack(spacing: 24) {
            Image(systemName: model.paused ? "pause.fill" : "play.fill")
            Text(clock(model.time)).monospacedDigit()
            Spacer()
            Label("10 s", systemImage: "arrow.left.and.right")
            Label("Audio et sous-titres", systemImage: "chevron.down")
            Spacer()
            Text(clock(model.duration)).monospacedDigit()
          }.font(.callout)
        }.padding(90)
          .background(
            LinearGradient(
              colors: [.clear, .clear, .black.opacity(0.94)], startPoint: .top, endPoint: .bottom))
      }
    }
    .ignoresSafeArea()
    .focusable(!tracks && !model.failed)
    .focused($focused)
    .focusEffectDisabled()
    .onTapGesture { if !tracks { model.toggle() } }
    .onPlayPauseCommand { model.toggle() }
    .onMoveCommand { direction in
      guard !tracks, !model.failed else { return }
      switch direction {
      case .left: model.seek(-10000)
      case .right: model.seek(10000)
      case .down: if model.ready { tracks = true }
      default: model.show()
      }
    }
    .onExitCommand { if tracks { closeTracks() } else { dismiss() } }
    .onChange(of: phase) { _, value in
      if value == .background {
        model.stop()
        dismiss()
      }
    }
    .onAppear {
      focused = true
      model.begin()
    }
    .onDisappear { model.stop() }
    .task {
      while !Task.isCancelled {
        model.tick()
        if model.ended {
          dismiss()
          return
        }
        try? await Task.sleep(for: .milliseconds(300))
      }
    }
  }

  func closeTracks() {
    tracks = false
    focused = true
    model.show()
  }

  var trackPanel: some View {
    HStack {
      Spacer()
      ScrollView {
        VStack(alignment: .leading, spacing: 28) {
          Button("Retour au film") { closeTracks() }.focused($trackFocus).onAppear {
            trackFocus = true
          }
          ForEach([true, false], id: \.self) { audio in
            Text(audio ? "Audio" : "Sous-titres").font(.title3.bold())
            let p = model.player
            let names = (audio ? p.audioTrackNames : p.videoSubTitlesNames) as? [String] ?? []
            let ids = (audio ? p.audioTrackIndexes : p.videoSubTitlesIndexes) as? [NSNumber] ?? []
            if ids.isEmpty { Text("Aucune piste").foregroundStyle(.secondary) }
            ForEach(0..<min(names.count, ids.count), id: \.self) { index in
              let id = ids[index].int32Value
              let current = audio ? p.currentAudioTrackIndex : p.currentVideoSubTitleIndex
              Button {
                if audio { p.currentAudioTrackIndex = id } else { p.currentVideoSubTitleIndex = id }
                closeTracks()
              } label: {
                HStack {
                  Text(id < 0 ? "Désactiver" : names[index]).lineLimit(1)
                  Spacer()
                  if id == current { Image(systemName: "checkmark") }
                }
              }
            }
          }
        }.padding(65)
      }.frame(width: 720).background(Color.black.opacity(0.60)).background(.ultraThinMaterial)
    }
  }
}
