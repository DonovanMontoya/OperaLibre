import SwiftUI
import WidgetKit

private struct Entry: TimelineEntry {
    let date = Date()
    let book: ResumeWidgetBook?
}

private struct Provider: TimelineProvider {
    func placeholder(in context: Context) -> Entry {
        Entry(book: ResumeWidgetBook(identity: "preview", title: "Alice’s Adventures in Wonderland",
                                     author: "Lewis Carroll", remaining: "4m", percent: 68,
                                     artwork: Bundle.main.url(forResource: "Alice", withExtension: "png").flatMap { try? Data(contentsOf: $0) }))
    }

    func getSnapshot(in context: Context, completion: @escaping (Entry) -> Void) {
        completion(context.isPreview ? placeholder(in: context) : Entry(book: .read()))
    }

    func getTimeline(in context: Context, completion: @escaping (Timeline<Entry>) -> Void) {
        completion(Timeline(entries: [Entry(book: .read())], policy: .never))
    }
}

/// The open book from the app icon, without its background and sound bars; fills with the foreground style.
private struct BookMark: Shape {
    func path(in rect: CGRect) -> Path {
        var pages = Path()
        for mirrored in [false, true] {
            // Points on the icon's 1024 grid, normalised to the book's 713 × 553 bounds.
            func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
                let x = (x - 155) / 713, y = (y - 295) / 553
                return CGPoint(x: rect.minX + (mirrored ? 1 - x : x) * rect.width, y: rect.minY + y * rect.height)
            }
            pages.move(to: point(155, 295))
            pages.addQuadCurve(to: point(502, 640), control: point(430, 380))
            pages.addLine(to: point(502, 848))
            pages.addQuadCurve(to: point(155, 690), control: point(380, 700))
            pages.closeSubpath()
        }
        return pages
    }
}

struct ResumeWidgetView: View {
    @Environment(\.widgetFamily) private var family
    let book: ResumeWidgetBook?
    private let image: UIImage?
    private let ink: Color
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    private let tint: Color
    private let accent: Color

    private var background: some View {
        ZStack {
            LinearGradient(colors: [.white, tint], startPoint: .topTrailing, endPoint: .bottomLeading)
            EllipticalGradient(colors: [accent, accent.opacity(0.8), accent.opacity(0)],
                               center: UnitPoint(x: 1, y: 0.90), endRadiusFraction: 0.90)
            if !reduceTransparency {
                EllipticalGradient(colors: [.white.opacity(0.75), .clear],
                                   center: UnitPoint(x: 0.34, y: 0.02), endRadiusFraction: 0.64)
                LinearGradient(stops: [
                    .init(color: .clear, location: 0.33),
                    .init(color: .white.opacity(0.34), location: 0.48),
                    .init(color: .clear, location: 0.72)
                ], startPoint: .topLeading, endPoint: .bottomTrailing)
                grain
                ContainerRelativeShape().strokeBorder(
                    LinearGradient(colors: [.white.opacity(0.95), .white.opacity(0.12), .white.opacity(0.78)],
                                   startPoint: .topLeading, endPoint: .bottomTrailing), lineWidth: 1.2)
            }
        }
    }

    private var grain: some View {
        Canvas { context, size in
            let spacing: CGFloat = 1.25
            let dotSize: CGFloat = 0.75
            var light = Path()
            var dark = Path()
            // Keep the grain fixed between timeline snapshots.
            var seed: UInt32 = 91
            for y in stride(from: CGFloat.zero, to: size.height, by: spacing) {
                for x in stride(from: CGFloat.zero, to: size.width, by: spacing) {
                    seed = seed &* 1_664_525 &+ 1_013_904_223
                    let dot = CGRect(x: x, y: y, width: dotSize, height: dotSize)
                    switch seed >> 30 {
                    case 0: light.addRect(dot)
                    case 1: dark.addRect(dot)
                    default: break
                    }
                }
            }
            context.fill(light, with: .color(.white.opacity(0.20)))
            context.fill(dark, with: .color(.black.opacity(0.055)))
        }
        .accessibilityHidden(true)
    }

    init(book: ResumeWidgetBook?) {
        self.book = book
        let image = book?.artwork.flatMap { UIImage(data: $0) }
        self.image = image
        let (primary, secondary) = Self.coverColors(image?.cgImage)
        ink = Color(hue: primary.hue, saturation: primary.saturation * 0.70, brightness: 0.16)
        tint = Color(hue: primary.hue, saturation: primary.saturation * 0.48, brightness: 0.96)
        accent = Color(hue: secondary.hue, saturation: secondary.saturation * 0.46, brightness: 0.98)
    }

    private typealias Swatch = (hue: CGFloat, saturation: CGFloat)

    private static func coverColors(_ image: CGImage?) -> (Swatch, Swatch) {
        let neutral: Swatch = (0, 0)
        let side = 24
        guard let image, let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: side, height: side, bitsPerComponent: 8,
                                      bytesPerRow: side * 4, space: space,
                                      bitmapInfo: CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue),
              let data = context.data else { return (neutral, neutral) }
        context.draw(image, in: CGRect(x: 0, y: 0, width: side, height: side))
        let pixels = data.assumingMemoryBound(to: UInt8.self)
        // Prefer colorful areas over shadows and lettering, and cap the influence
        // of highly saturated details such as stickers.
        var buckets = [Int: (weight: Int, red: Int, green: Int, blue: Int)]()
        for offset in stride(from: 0, to: side * side * 4, by: 4) where pixels[offset + 3] >= 240 {
            let r = Int(pixels[offset]), g = Int(pixels[offset + 1]), b = Int(pixels[offset + 2])
            let chroma = max(r, g, b) - min(r, g, b)
            let weight = min(max(chroma - 6, 0), 48)
            guard weight > 0 else { continue }
            let key = (r >> 5) * 64 + (g >> 5) * 8 + (b >> 5)
            let old = buckets[key] ?? (0, 0, 0, 0)
            buckets[key] = (old.weight + weight, old.red + r * weight, old.green + g * weight, old.blue + b * weight)
        }
        let swatches: [Swatch] = buckets.sorted {
            ($0.value.weight, $0.key) > ($1.value.weight, $1.key)
        }.map { _, bucket in
            let scale = CGFloat(bucket.weight * 255)
            let color = UIColor(red: CGFloat(bucket.red) / scale, green: CGFloat(bucket.green) / scale,
                                blue: CGFloat(bucket.blue) / scale, alpha: 1)
            var hue: CGFloat = 0, saturation: CGFloat = 0
            color.getHue(&hue, saturation: &saturation, brightness: nil, alpha: nil)
            return (hue, saturation)
        }
        guard let primary = swatches.first else { return (neutral, neutral) }
        let secondary = swatches.dropFirst().first { swatch in
            let distance = abs(swatch.hue - primary.hue)
            return min(distance, 1 - distance) >= 0.12
        }
        return (primary, secondary ?? primary)
    }

    @ViewBuilder private var cover: some View {
        if let image {
            Image(uiImage: image).resizable().scaledToFill()
        } else {
            ZStack {
                Color(red: 0.37, green: 0.13, blue: 0.10)
                Image(systemName: "book.closed.fill").font(.largeTitle).foregroundStyle(.white)
            }
        }
    }

    private func artwork(_ side: CGFloat) -> some View {
        cover.frame(width: side, height: side)
            .clipShape(RoundedRectangle(cornerRadius: 10))
            .shadow(color: .black.opacity(0.18), radius: 3, y: 2)
            .accessibilityHidden(true)
    }

    @ViewBuilder private var details: some View {
        if let book {
            Text(verbatim: book.title).font(.headline).lineLimit(family == .systemLarge ? 2 : 1)
            if family != .systemSmall, let author = book.author {
                Text(verbatim: author).font(.subheadline).lineLimit(1)
            }
            if family != .systemSmall, let remaining = book.remaining {
                Text("\(remaining) left").font(.caption)
            }
        }
    }

    // Solid rather than glass: WidgetKit renders widgets as snapshots and drops live glass effects.
    private var action: some View {
        Label("Resume", systemImage: "play.fill").font(.caption.bold())
            .padding(.horizontal, 12).padding(.vertical, 6)
            .foregroundStyle(.white).background(ink, in: Capsule())
    }

    private var content: some View {
        GeometryReader { geo in
            if book == nil {
                VStack(alignment: .leading, spacing: 8) {
                    BookMark().frame(width: 28, height: 22).accessibilityHidden(true)
                    Text("Continue listening").font(.headline)
                    Text("Start an audiobook in OperaLibre.").font(.caption)
                }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            } else if family == .systemMedium {
                HStack(spacing: 14) {
                    artwork(min(geo.size.height, geo.size.width * 0.40))
                    VStack(alignment: .leading, spacing: 4) {
                        BookMark().frame(width: 24, height: 19)
                            .frame(maxWidth: .infinity, alignment: .trailing)
                            .accessibilityHidden(true)
                        Spacer(minLength: 0)
                        details
                        action.padding(.top, 4)
                    }
                }
            } else {
                VStack(alignment: .leading, spacing: 5) {
                    artwork(min(geo.size.width, geo.size.height * (family == .systemLarge ? 0.54 : 0.50)))
                        .frame(maxWidth: .infinity, alignment: family == .systemLarge ? .center : .leading)
                    Spacer(minLength: 0)
                    details
                    if family == .systemLarge, let percent = book?.percent {
                        ProgressView(value: Double(percent), total: 100).tint(ink)
                            .accessibilityLabel("Book progress")
                    }
                    action
                }
            }
        }
        .foregroundStyle(ink)
        .widgetURL(book?.resumeURL)
        .privacySensitive(book != nil)
    }

    var body: some View {
        if #available(iOS 17, *) {
            content.containerBackground(for: .widget) { background }
        } else {
            content.padding().background(background)
        }
    }
}

struct ResumeWidget: Widget {
    var body: some WidgetConfiguration {
        StaticConfiguration(kind: ResumeWidgetBook.kind, provider: Provider()) { entry in
            ResumeWidgetView(book: entry.book)
        }
        .configurationDisplayName("Continue listening")
        .description("Resume your current audiobook.")
        .supportedFamilies([.systemSmall, .systemMedium, .systemLarge])
    }
}
