// 選單列的圖示：單色的單根羽毛（PRODUCT §15）。黑色畫在透明底上，App 把它設成 template，
// 系統依選單列的深淺自己上色。
//
//   swiftc -O scripts/menubar-icon.swift -o target/menubar-icon && target/menubar-icon assets/menubar-feather.png
//
// 36×36 像素（選單列的 18pt，Retina 的兩倍）。
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let size = 36
let cs = CGColorSpace(name: CGColorSpace.sRGB)!
guard
    let ctx = CGContext(
        data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
else { fatalError("CGContext") }
let ink = CGColor(colorSpace: cs, components: [0, 0, 0, 1])!

// 和 App 圖示同一根羽毛的畫法，縮小、往右斜；細節只留羽軸與兩道分岔，小尺寸才看得清楚。
let L: CGFloat = 30
let w: CGFloat = 8.5
let bend: CGFloat = 5
ctx.translateBy(x: 9, y: 3)
ctx.rotate(by: -0.42)

let tip = CGPoint(x: bend, y: L)
let vane = CGMutablePath()
vane.move(to: CGPoint(x: 0, y: L * 0.14))
vane.addCurve(
    to: tip, control1: CGPoint(x: -w * 1.15, y: L * 0.32),
    control2: CGPoint(x: -w * 0.35 + bend * 0.5, y: L * 0.92))
vane.addCurve(
    to: CGPoint(x: w * 0.04, y: L * 0.22), control1: CGPoint(x: w * 0.30 + bend * 0.9, y: L * 0.80),
    control2: CGPoint(x: w * 0.85, y: L * 0.42))
vane.closeSubpath()

ctx.beginTransparencyLayer(auxiliaryInfo: nil)
ctx.setFillColor(ink)
ctx.addPath(vane)
ctx.fillPath()
// 羽軸與分岔：挖空成細縫。
ctx.setBlendMode(.destinationOut)
let rachis = CGMutablePath()
rachis.move(to: CGPoint(x: 0, y: L * 0.16))
rachis.addQuadCurve(to: CGPoint(x: bend * 0.85, y: L * 0.9), control: CGPoint(x: bend * 0.05, y: L * 0.6))
ctx.addPath(rachis)
ctx.setStrokeColor(ink)
ctx.setLineWidth(1.3)
ctx.setLineCap(.round)
ctx.strokePath()
// (高度, 哪一邊, 切進去多深)：外側（左）兩道、內側（右）一道，像羽枝分開的地方。
for (t, side, depth) in [(0.40, -1.0, 0.85), (0.62, -1.0, 0.8), (0.52, 1.0, 0.75)] as [(CGFloat, CGFloat, CGFloat)] {
    let y = L * t
    let reach = w * (side < 0 ? 1.0 : 0.75) * (1.2 - t * 0.6)
    let cut = CGMutablePath()
    cut.move(to: CGPoint(x: side * reach * 1.4, y: y + L * 0.13))
    cut.addLine(to: CGPoint(x: side * reach * (1 - depth), y: y - L * 0.01))
    cut.addLine(to: CGPoint(x: side * reach * 1.4, y: y + L * 0.05))
    cut.closeSubpath()
    ctx.addPath(cut)
    ctx.fillPath()
}
ctx.setBlendMode(.normal)
ctx.endTransparencyLayer()
// 羽管：羽片下面露出來的一小段。
let quill = CGMutablePath()
quill.move(to: CGPoint(x: 0.6, y: L * 0.18))
quill.addLine(to: CGPoint(x: -0.4, y: -1))
ctx.addPath(quill)
ctx.setStrokeColor(ink)
ctx.setLineWidth(1.6)
ctx.setLineCap(.round)
ctx.strokePath()

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "menubar-feather.png"
let url = URL(fileURLWithPath: out)
guard let image = ctx.makeImage(),
    let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil)
else { fatalError("PNG") }
CGImageDestinationAddImage(dest, image, nil)
guard CGImageDestinationFinalize(dest) else { fatalError("寫不進 \(out)") }
print(out)
