import SwiftUI

@main
struct RottentTV: App {
  var body: some Scene {
    WindowGroup { Home().preferredColorScheme(.dark) }
  }
}

private let lavender = Color(red: 0.72, green: 0.66, blue: 1)
private let ink = Color(red: 0.045, green: 0.044, blue: 0.089)
private let mint = Color(red: 0.49, green: 0.91, blue: 0.82)

struct Home: View {
  @StateObject private var discovery = Discovery()
  @StateObject private var library = Library()
  @State private var address = ""
  @State private var manual = false
  @State private var query = ""
  @State private var section = "Tout"
  @State private var searching = false
  @State private var revision = 0
  @FocusState private var selected: String?

  private var visible: [Video] {
    library.videos.filter { video in
      (section == "Tout" || section == video.source
        || (section == "Reprendre" && video.position > 0))
        && (query.isEmpty || video.filename.localizedCaseInsensitiveContains(query)
          || video.title.localizedCaseInsensitiveContains(query))
    }
  }

  var body: some View {
    ZStack {
      ink.ignoresSafeArea()
      RadialGradient(
        colors: [Color(red: 0.25, green: 0.18, blue: 0.49), .clear],
        center: .init(x: 0.83, y: 0.07), startRadius: 0, endRadius: 1080
      ).ignoresSafeArea()
      if library.remote == nil { pairing } else { catalog }
      if library.opening {
        Color.black.opacity(0.7).ignoresSafeArea()
        ProgressView("Préparation du film…")
      }
    }
    .tint(lavender)
    .onChange(of: library.playback?.id) { _, value in
      if value == nil { selected = nil }
    }
    .fullScreenCover(item: $library.playback, onDismiss: { revision += 1 }) { player in
      PlayerView(model: player)
    }
    #if DEBUG && targetEnvironment(simulator)
      .task {
        if let endpoint = ProcessInfo.processInfo.environment["ROTTENT_TEST_HOST"] {
          library.connect(endpoint)
        }
      }
      .onChange(of: library.videos.count) { _, _ in
        if let source = ProcessInfo.processInfo.environment["ROTTENT_TEST_PLAY"],
          let video = library.videos.first(where: { $0.source == source })
        {
          library.play(video)
        }
      }
    #endif
  }

  var logo: some View {
    HStack(spacing: 10) {
      Image("Moka").resizable().scaledToFit().frame(width: 84, height: 84)
      Text("Rottent").font(.system(size: 44, weight: .bold, design: .rounded))
      Text("TV").font(.system(size: 27, weight: .bold, design: .rounded))
        .foregroundStyle(lavender).padding(.horizontal, 12).padding(.vertical, 5)
        .background(lavender.opacity(0.16), in: RoundedRectangle(cornerRadius: 10))
    }
  }

  var pairing: some View {
    HStack(spacing: 110) {
      VStack(alignment: .leading, spacing: 28) {
        logo.padding(.bottom, 32)
        if library.connecting {
          Text(library.code.isEmpty ? "Connexion au Mac" : "Vérifie le code")
            .font(.system(size: 68, weight: .bold))
          if !library.code.isEmpty {
            Text(library.code.prefix(3) + " " + library.code.suffix(3))
              .font(.system(size: 100, weight: .semibold, design: .monospaced)).foregroundStyle(
                lavender)
            Text("Si les codes correspondent, sélectionne « Autoriser » sur ton Mac.")
              .foregroundStyle(.secondary)
          } else {
            ProgressView()
          }
          Button("Annuler") { library.disconnect() }.padding(.top, 20)
        } else {
          Text("Connecte ton Mac").font(.system(size: 66, weight: .bold))
          Text("Dans Rottent sur ton Mac, ouvre Apple TV puis active le partage sur ce réseau.")
            .font(.system(size: 33)).foregroundStyle(.white.opacity(0.72)).lineSpacing(6)
          if !library.error.isEmpty { Text(library.error).font(.callout).foregroundStyle(.orange) }
          if !manual {
            ForEach(discovery.hosts.sorted(by: { $0.key < $1.key }), id: \.key) { host in
              Button {
                library.connect(host.value)
              } label: {
                Label(host.key + "   " + host.value, systemImage: "desktopcomputer")
              }
            }
            if discovery.hosts.isEmpty {
              HStack(spacing: 20) {
                ProgressView()
                Text("Recherche sur le réseau local…").font(.callout).foregroundStyle(lavender)
              }.padding(.vertical, 12)
            }
            Button("Saisir une adresse") { manual = true }.padding(.top, 8)
          } else {
            TextField("Adresse IP et port", text: $address).autocorrectionDisabled()
              .textInputAutocapitalization(.never)
            HStack(spacing: 34) {
              Button("Connexion") { library.connect(address) }
              Button("Retour") { manual = false }
            }
          }
        }
      }.frame(maxWidth: 850, alignment: .leading)
      Spacer()
      ZStack {
        ForEach(0..<4) { i in
          Circle().stroke(lavender.opacity(0.24 - Double(i) * 0.05), lineWidth: 2)
            .frame(width: CGFloat(420 + 112 * i))
        }
        Image("Moka").resizable().scaledToFit().frame(width: 480)
          .shadow(color: .black.opacity(0.36), radius: 28, y: 32)
      }.frame(width: 610)
    }.padding(.horizontal, 84)
  }

  var catalog: some View {
    VStack(alignment: .leading, spacing: 26) {
      HStack(spacing: 32) {
        logo
        Spacer()
        if library.refreshing { ProgressView() }
        Button {
          searching.toggle()
          query = ""
        } label: {
          Image(systemName: "magnifyingglass")
        }.accessibilityLabel("Rechercher")
        Button {
          library.refresh()
        } label: {
          Image(systemName: "arrow.clockwise")
        }.accessibilityLabel("Actualiser")
        Button {
          library.disconnect()
          section = "Tout"
          query = ""
          searching = false
        } label: {
          Label("Changer de Mac", systemImage: "desktopcomputer")
        }
      }
      if searching {
        TextField("Titre ou nom de fichier", text: $query).autocorrectionDisabled()
      }
      HStack(spacing: 34) {
        ForEach(["Tout", "Reprendre", "Mac", "R2"], id: \.self) { s in
          Button {
            section = s
          } label: {
            HStack(spacing: 12) {
              if s == section { Circle().fill(mint).frame(width: 12, height: 12) }
              Text(s)
            }
          }
        }
        Spacer()
        Text("\(visible.count) vidéo\(visible.count == 1 ? "" : "s")").foregroundStyle(.secondary)
      }.padding(.vertical, 12)
      if !library.error.isEmpty { Text(library.error).font(.callout).foregroundStyle(.orange) }
      if !library.cloudMessage.isEmpty {
        Text(library.cloudMessage).font(.callout).foregroundStyle(lavender)
      }
      if visible.isEmpty {
        Spacer()
        VStack(spacing: 24) {
          if library.refreshing {
            ProgressView("Chargement de la bibliothèque…")
          } else {
            Image(systemName: "film.stack").font(.system(size: 68)).foregroundStyle(lavender)
            Text(section == "Reprendre" ? "Aucune lecture en cours" : "Aucune vidéo ici").font(
              .title2.bold())
            Text(
              query.isEmpty
                ? "Choisis une autre rubrique ou actualise la bibliothèque."
                : "Essaie un autre titre."
            )
            .foregroundStyle(.secondary)
          }
        }.frame(maxWidth: .infinity)
        Spacer()
      } else {
        ScrollView {
          LazyVGrid(
            columns: Array(repeating: GridItem(.flexible(), spacing: 38), count: 4), spacing: 46
          ) {
            ForEach(visible) { video in
              Button {
                library.play(video)
              } label: {
                Tile(video: video, revision: revision)
              }.buttonStyle(.card).focused($selected, equals: video.id)
            }
          }.padding(.vertical, 28).padding(.horizontal, 16)
        }.scrollClipDisabled(false)
        Text(library.videos.first(where: { $0.id == selected })?.filename ?? "Bibliothèque du Mac")
          .font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle)
      }
    }.padding(.horizontal, 20)
  }
}

struct Tile: View {
  let video: Video
  let revision: Int
  var body: some View {
    let local = video.source == "Mac"
    let accent = local ? lavender : mint
    let hues: [Double] = local ? [0.68, 0.63, 0.73, 0.79] : [0.49, 0.54, 0.57, 0.45]
    let hue = hues[(Int(video.id.prefix(2), radix: 16) ?? 0) % hues.count]
    let tint = Color(hue: hue, saturation: 0.66, brightness: 0.56)
    ZStack(alignment: .leading) {
      LinearGradient(
        colors: [tint, ink.opacity(0.94)], startPoint: .topTrailing, endPoint: .bottomLeading)
      GeometryReader { geo in
        ForEach(0..<4) { index in
          let side = geo.size.width * (0.36 + Double(index) * 0.2)
          Circle().stroke(accent.opacity(0.09), lineWidth: 22).frame(width: side, height: side)
            .position(x: geo.size.width * 0.89, y: geo.size.height * 0.09)
        }
      }.clipped()
      VStack(alignment: .leading, spacing: 10) {
        HStack {
          Label(video.source, systemImage: local ? "desktopcomputer" : "cloud.fill")
          Spacer()
          Text(video.quality ?? video.format)
        }.font(.system(size: 23, weight: .semibold)).foregroundStyle(accent)
        Spacer()
        Text(video.title).font(.system(size: 32, weight: .bold)).foregroundStyle(.white)
          .multilineTextAlignment(.leading).lineLimit(2)
        if video.position > 0 {
          Label(clock(video.position), systemImage: "play.fill").font(.caption2).foregroundStyle(
            accent)
        }
      }.padding(26)
    }.frame(maxWidth: .infinity).frame(height: 230)
  }
}
