// Plume 的 App 圖示（「雙羽」）：晨空的漸層上，一白一粉兩根羽毛，羽尖相向。
//
//   swiftc -O scripts/icon.swift -o target/icon && target/icon assets/icon-1024.png
//
// 只用 CoreGraphics 畫，不需要其他工具；scripts/package-macos.sh 從這張 1024 的圖做 icns。
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let size = 1024
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
guard
    let ctx = CGContext(
        data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
else { fatalError("CGContext") }

func rgb(_ v: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(
        colorSpace: cs,
        components: [
            CGFloat((v >> 16) & 0xff) / 255, CGFloat((v >> 8) & 0xff) / 255, CGFloat(v & 0xff) / 255, a,
        ])!
}

// macOS 圖示的格線：本體 824×824，圓角約 185。
let body = CGRect(x: 100, y: 100, width: 824, height: 824)
let squircle = CGPath(roundedRect: body, cornerWidth: 186, cornerHeight: 186, transform: nil)

// 落在桌面上的影子。
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 30, color: rgb(0x0b2a44, 0.30))
ctx.addPath(squircle)
ctx.setFillColor(rgb(0x2a6fa8))
ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(squircle)
ctx.clip()
// 晨空：上面是天藍，往下沉到 Plume 的藍。
let sky = CGGradient(
    colorsSpace: cs, colors: [rgb(0x9ad8f2), rgb(0x5aa9d8), rgb(0x2a6fa8)] as CFArray,
    locations: [0, 0.55, 1])!
ctx.drawLinearGradient(
    sky, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: [])
// 左上的窗光。
let glow = CGGradient(
    colorsSpace: cs, colors: [rgb(0xffffff, 0.45), rgb(0xffffff, 0)] as CFArray,
    locations: [0, 1])!
ctx.drawRadialGradient(
    glow, startCenter: CGPoint(x: 300, y: 820), startRadius: 0,
    endCenter: CGPoint(x: 300, y: 820), endRadius: 560, options: [])

/// 一根羽毛：基部在 `base`，往 `angle`（弧度，0 是正上方，正的往左）長 `length`。
func feather(
    base: CGPoint, angle: CGFloat, length L: CGFloat, width w: CGFloat, bend: CGFloat,
    vane: CGColor, edge: CGColor, rachis: CGColor
) {
    ctx.saveGState()
    ctx.translateBy(x: base.x, y: base.y)
    ctx.rotate(by: angle)
    // 羽片：左右兩條曲線，左寬右窄；整根往 bend 的方向彎。
    let tip = CGPoint(x: bend, y: L)
    let v = CGMutablePath()
    v.move(to: CGPoint(x: 0, y: L * 0.12))
    // 外側寬、內側窄；最寬在三分之一高的地方，羽尖收得細。
    v.addCurve(
        to: tip, control1: CGPoint(x: -w * 1.15, y: L * 0.30),
        control2: CGPoint(x: -w * 0.35 + bend * 0.5, y: L * 0.92))
    v.addCurve(
        to: CGPoint(x: w * 0.04, y: L * 0.20), control1: CGPoint(x: w * 0.30 + bend * 0.9, y: L * 0.80),
        control2: CGPoint(x: w * 0.78, y: L * 0.40))
    v.closeSubpath()

    ctx.beginTransparencyLayer(auxiliaryInfo: nil)
    // 羽片本身：從羽根到羽尖淡淡的漸層。
    ctx.saveGState()
    ctx.addPath(v)
    ctx.clip()
    let g = CGGradient(colorsSpace: cs, colors: [edge, vane] as CFArray, locations: [0, 0.7])!
    ctx.drawLinearGradient(
        g, start: CGPoint(x: 0, y: L * 0.1), end: tip, options: [])
    ctx.restoreGState()
    // 羽枝的分岔：從邊緣往羽軸切進去的細縫。
    ctx.setBlendMode(.destinationOut)
    ctx.setFillColor(rgb(0x000000))
    for (t, side, depth) in [
        (0.30, -1.0, 0.62), (0.50, -1.0, 0.50), (0.68, -1.0, 0.40),
    ] as [(CGFloat, CGFloat, CGFloat)] {
        let y = L * t
        let reach = w * (side < 0 ? 1.0 : 0.8) * (1.15 - t * 0.6)
        let cut = CGMutablePath()
        cut.move(to: CGPoint(x: side * reach * 1.2, y: y + L * 0.05))
        cut.addLine(to: CGPoint(x: side * reach * (1 - depth), y: y - L * 0.02))
        cut.addLine(to: CGPoint(x: side * reach * 1.2, y: y + L * 0.012))
        cut.closeSubpath()
        ctx.addPath(cut)
        ctx.fillPath()
    }
    ctx.setBlendMode(.normal)
    // 羽軸：從羽根下面一點的羽管，彎到羽尖附近。
    let r = CGMutablePath()
    r.move(to: CGPoint(x: 0, y: -L * 0.06))
    r.addQuadCurve(to: CGPoint(x: bend * 0.9, y: L * 0.95), control: CGPoint(x: bend * 0.05, y: L * 0.6))
    ctx.addPath(r)
    ctx.setStrokeColor(rachis)
    ctx.setLineWidth(abs(w) * 0.075)
    ctx.setLineCap(.round)
    ctx.strokePath()
    ctx.endTransparencyLayer()
    ctx.restoreGState()
}

// 兩根羽毛的影子一起畫在一層裡，才不會互相疊黑。
ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 26, color: rgb(0x0b2a44, 0.22))
ctx.beginTransparencyLayer(auxiliaryInfo: nil)
// 粉：右邊，往左上彎。
feather(
    base: CGPoint(x: 668, y: 240), angle: 0.08, length: 540, width: -118, bend: -118,
    vane: rgb(0xfde0ec), edge: rgb(0xed86b3), rachis: rgb(0xd86a9b))
// 白：左邊，往右上彎，羽尖和粉的相向。
feather(
    base: CGPoint(x: 352, y: 215), angle: -0.08, length: 580, width: 134, bend: 128,
    vane: rgb(0xffffff), edge: rgb(0xcfe6f4), rachis: rgb(0x93bcd8))
ctx.endTransparencyLayer()
ctx.restoreGState()

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icon-1024.png"
let url = URL(fileURLWithPath: out)
guard let image = ctx.makeImage(),
    let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
else { fatalError("PNG") }
CGImageDestinationAddImage(dest, image, nil)
guard CGImageDestinationFinalize(dest) else { fatalError("寫不進 \(out)") }
print(out)
