// Build the layered Apple TV icons and Top Shelf from Rottent's own Dock art.
import AppKit

let catalog = URL(fileURLWithPath: "tvOS/Resources/Assets.xcassets", isDirectory: true)
let brand = catalog.appendingPathComponent("TVBrand.brandassets")
let cat = NSImage(contentsOfFile: "assets/art/dock.png")!
func metadata(_ dir: URL, _ extra: [String: Any] = [:]) throws {
  try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
  var data = extra
  data["info"] = ["version": 1, "author": "xcode"] as [String: Any]
  try JSONSerialization.data(withJSONObject: data, options: [.prettyPrinted, .sortedKeys]).write(
    to: dir.appendingPathComponent("Contents.json"))
}
try metadata(catalog)
func render(_ dir: URL, _ layer: String, _ w: Int, _ h: Int, _ scales: [Int]) throws {
  let images = scales.map { ["idiom": "tv", "scale": "\($0)x", "filename": "Image\($0).png"] }
  try metadata(dir, ["images": images])
  for scale in scales {
    let alpha = layer == "Moka" || layer == "Halo"
    let bitmap = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: w * scale, pixelsHigh: h * scale, bitsPerSample: 8,
      samplesPerPixel: alpha ? 4 : 3, hasAlpha: alpha, isPlanar: false, colorSpaceName: .deviceRGB,
      bytesPerRow: 0, bitsPerPixel: 0)!
    bitmap.size = NSSize(width: w, height: h)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let rect = NSRect(x: 0, y: 0, width: w, height: h)
    let size = CGFloat(h)
    if !alpha {
      NSGradient(
        starting: NSColor(srgbRed: 0.19, green: 0.13, blue: 0.39, alpha: 1),
        ending: NSColor(srgbRed: 0.045, green: 0.04, blue: 0.11, alpha: 1))!.draw(
          in: rect, angle: 240)
    }
    if layer == "Halo" || layer == "Banner" {
      let shine = NSColor(srgbRed: 0.46, green: 0.34, blue: 1, alpha: 0.62)
      NSGradient(starting: shine, ending: shine.withAlphaComponent(0))!.draw(
        in: rect, relativeCenterPosition: NSPoint(x: 0, y: 0))
    }
    if layer == "Moka" || layer == "Banner" {
      let side = size * (layer == "Banner" ? 0.73 : 1)
      cat.draw(
        in: NSRect(x: rect.midX - side / 2, y: rect.midY - side / 2, width: side, height: side))
    }
    NSGraphicsContext.restoreGraphicsState()
    try bitmap.representation(using: .png, properties: [:])!.write(
      to: dir.appendingPathComponent("Image\(scale).png"))
  }
}
var assets = [[String: String]]()
for (w, h) in [(400, 240), (1280, 768)] {
  let file = "Icon\(w).imagestack"
  let stack = brand.appendingPathComponent(file)
  assets.append(["size": "\(w)x\(h)", "role": "primary-app-icon", "idiom": "tv", "filename": file])
  let layers = ["Moka", "Halo", "Base"]
  try metadata(stack, ["layers": layers.map { ["filename": $0 + ".imagestacklayer"] }])
  for layer in layers {
    let dir = stack.appendingPathComponent(layer + ".imagestacklayer")
    try metadata(dir)
    try render(
      dir.appendingPathComponent("Content.imageset"), layer, w, h, w == 400 ? [1, 2] : [1])
  }
}
for w in [1920, 2320] {
  let file = "Shelf\(w).imageset"
  assets.append([
    "size": "\(w)x720", "role": w == 1920 ? "top-shelf-image" : "top-shelf-image-wide",
    "idiom": "tv", "filename": file,
  ])
  try render(brand.appendingPathComponent(file), "Banner", w, 720, [1, 2])
}
try metadata(brand, ["assets": assets])
let logo = catalog.appendingPathComponent("Moka.imageset")
try metadata(logo, ["images": [["idiom": "universal", "scale": "1x", "filename": "Moka.png"]]])
try Data(contentsOf: URL(fileURLWithPath: "assets/art/dock.png")).write(
  to: logo.appendingPathComponent("Moka.png"))
