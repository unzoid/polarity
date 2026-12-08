import CoreGraphics
import Foundation
import SwiftUI

/// Pure-Swift W3C SVG `d` path parser supporting M/L/H/V/C/S/Q/T/A/Z (absolute & relative),
/// used to render Polarity's desktop isometric `EmptyArt` and rating brand marks natively at any DPI.
public enum PolarSVGPath {
    /// Parses an SVG `d` attribute string into a `CGPath` in its native `viewBox` coordinate space.
    public static func cgPath(from d: String) -> CGPath {
        let path = CGMutablePath()
        var scanner = ScannerState(d)
        var current = CGPoint.zero
        var subpathStart = CGPoint.zero
        var lastCubicControl: CGPoint?
        var lastQuadControl: CGPoint?
        var activeCommand: Character?

        parseLoop: while true {
            scanner.skipWhitespaceAndCommas()
            if scanner.isAtEnd { break parseLoop }
            let iterStart = scanner.idx

            let cmd: Character
            if let nextCmd = scanner.peekCommand() {
                scanner.advance()
                cmd = nextCmd
                activeCommand = nextCmd
            } else if let prev = activeCommand {
                // Implicit repeated command (`M` repeats as `L`, `m` repeats as `l`).
                cmd = prev == "M" ? "L" : (prev == "m" ? "l" : prev)
            } else {
                break parseLoop
            }

            switch cmd {
            case "M", "m":
                guard let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let pt = cmd == "m" ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.move(to: pt)
                current = pt
                subpathStart = pt
                lastCubicControl = nil
                lastQuadControl = nil

            case "L", "l":
                guard let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let pt = cmd == "l" ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addLine(to: pt)
                current = pt
                lastCubicControl = nil
                lastQuadControl = nil

            case "H", "h":
                guard let x = scanner.nextDouble() else { break parseLoop }
                let pt = CGPoint(x: cmd == "h" ? current.x + x : x, y: current.y)
                path.addLine(to: pt)
                current = pt
                lastCubicControl = nil
                lastQuadControl = nil

            case "V", "v":
                guard let y = scanner.nextDouble() else { break parseLoop }
                let pt = CGPoint(x: current.x, y: cmd == "v" ? current.y + y : y)
                path.addLine(to: pt)
                current = pt
                lastCubicControl = nil
                lastQuadControl = nil

            case "C", "c":
                guard let x1 = scanner.nextDouble(), let y1 = scanner.nextDouble(),
                      let x2 = scanner.nextDouble(), let y2 = scanner.nextDouble(),
                      let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let rel = (cmd == "c")
                let c1 = rel ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
                let c2 = rel ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
                let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addCurve(to: end, control1: c1, control2: c2)
                current = end
                lastCubicControl = c2
                lastQuadControl = nil

            case "S", "s":
                guard let x2 = scanner.nextDouble(), let y2 = scanner.nextDouble(),
                      let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let rel = (cmd == "s")
                let c1: CGPoint = if let prev = lastCubicControl {
                    CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
                } else {
                    current
                }
                let c2 = rel ? CGPoint(x: current.x + x2, y: current.y + y2) : CGPoint(x: x2, y: y2)
                let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addCurve(to: end, control1: c1, control2: c2)
                current = end
                lastCubicControl = c2
                lastQuadControl = nil

            case "Q", "q":
                guard let x1 = scanner.nextDouble(), let y1 = scanner.nextDouble(),
                      let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let rel = (cmd == "q")
                let c = rel ? CGPoint(x: current.x + x1, y: current.y + y1) : CGPoint(x: x1, y: y1)
                let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addQuadCurve(to: end, control: c)
                current = end
                lastQuadControl = c
                lastCubicControl = nil

            case "T", "t":
                guard let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let rel = (cmd == "t")
                let c: CGPoint = if let prev = lastQuadControl {
                    CGPoint(x: 2 * current.x - prev.x, y: 2 * current.y - prev.y)
                } else {
                    current
                }
                let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                path.addQuadCurve(to: end, control: c)
                current = end
                lastQuadControl = c
                lastCubicControl = nil

            case "A", "a":
                guard let rx = scanner.nextDouble(), let ry = scanner.nextDouble(),
                      let rotation = scanner.nextDouble(),
                      let largeArc = scanner.nextFlag(), let sweep = scanner.nextFlag(),
                      let x = scanner.nextDouble(), let y = scanner.nextDouble() else { break parseLoop }
                let rel = (cmd == "a")
                let end = rel ? CGPoint(x: current.x + x, y: current.y + y) : CGPoint(x: x, y: y)
                addSVGArc(
                    to: path,
                    from: current,
                    to: end,
                    rx: abs(rx),
                    ry: abs(ry),
                    xAxisRotationDegrees: rotation,
                    largeArc: largeArc,
                    sweep: sweep
                )
                current = end
                lastCubicControl = nil
                lastQuadControl = nil

            case "Z", "z":
                path.closeSubpath()
                current = subpathStart
                lastCubicControl = nil
                lastQuadControl = nil
                activeCommand = nil

            default:
                break parseLoop
            }

            // Guarantee strict monotonic progress on every iteration so malformed tokens can never loop forever.
            if scanner.idx <= iterStart {
                break parseLoop
            }
        }
        return path
    }

    /// Returns a SwiftUI `Path` scaled to fit `rect` from the SVG `viewBox`.
    public static func path(from d: String, in rect: CGRect, viewBox: CGSize) -> Path {
        path(from: cgPath(from: d), in: rect, viewBox: viewBox)
    }

    /// Returns a SwiftUI `Path` stretching a pre-parsed `CGPath` from `viewBox` into `rect`.
    public static func path(from raw: CGPath, in rect: CGRect, viewBox: CGSize) -> Path {
        guard viewBox.width > 0, viewBox.height > 0 else { return Path(raw) }
        let sx = rect.width / viewBox.width
        let sy = rect.height / viewBox.height
        var t = CGAffineTransform(translationX: rect.minX, y: rect.minY)
            .scaledBy(x: sx, y: sy)
        if let scaled = raw.copy(using: &t) {
            return Path(scaled)
        }
        return Path(raw)
    }

    /// Returns a SwiftUI `Path` aspect-fit centered inside `rect` from a pre-parsed `CGPath` and `viewBox`.
    public static func aspectFitPath(from raw: CGPath, in rect: CGRect, viewBox: CGSize) -> Path {
        guard viewBox.width > 0, viewBox.height > 0, rect.width > 0, rect.height > 0 else {
            return Path(raw)
        }
        let scale = min(rect.width / viewBox.width, rect.height / viewBox.height)
        let dx = rect.minX + (rect.width - viewBox.width * scale) * 0.5
        let dy = rect.minY + (rect.height - viewBox.height * scale) * 0.5
        var t = CGAffineTransform(translationX: dx, y: dy)
            .scaledBy(x: scale, y: scale)
        if let scaled = raw.copy(using: &t) {
            return Path(scaled)
        }
        return Path(raw)
    }

    // MARK: - W3C SVG Elliptical Arc -> Cubic Bezier Approximation

    private static func addSVGArc(
        to path: CGMutablePath,
        from p1: CGPoint,
        to p2: CGPoint,
        rx rawRx: Double,
        ry rawRy: Double,
        xAxisRotationDegrees: Double,
        largeArc: Bool,
        sweep: Bool
    ) {
        if abs(p1.x - p2.x) < 1e-9 && abs(p1.y - p2.y) < 1e-9 { return }
        if rawRx < 1e-9 || rawRy < 1e-9 {
            path.addLine(to: p2)
            return
        }

        let phi = xAxisRotationDegrees * .pi / 180.0
        let cosPhi = cos(phi)
        let sinPhi = sin(phi)

        let dx2 = (Double(p1.x) - Double(p2.x)) * 0.5
        let dy2 = (Double(p1.y) - Double(p2.y)) * 0.5
        let x1p = cosPhi * dx2 + sinPhi * dy2
        let y1p = -sinPhi * dx2 + cosPhi * dy2

        var rx = rawRx
        var ry = rawRy
        let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry)
        if lambda > 1.0 {
            let s = sqrt(lambda)
            rx *= s
            ry *= s
        }

        let rx2 = rx * rx
        let ry2 = ry * ry
        let x1p2 = x1p * x1p
        let y1p2 = y1p * y1p

        let denom = rx2 * y1p2 + ry2 * x1p2
        let num = max(0.0, rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2)
        let coef = (largeArc == sweep ? -1.0 : 1.0) * (denom > 1e-12 ? sqrt(num / denom) : 0.0)
        let cxp = coef * ((rx * y1p) / ry)
        let cyp = coef * (-(ry * x1p) / rx)

        let cx = cosPhi * cxp - sinPhi * cyp + (Double(p1.x) + Double(p2.x)) * 0.5
        let cy = sinPhi * cxp + cosPhi * cyp + (Double(p1.y) + Double(p2.y)) * 0.5

        func vecAngle(_ ux: Double, _ uy: Double, _ vx: Double, _ vy: Double) -> Double {
            let dot = ux * vx + uy * vy
            let len = sqrt(ux * ux + uy * uy) * sqrt(vx * vx + vy * vy)
            guard len > 1e-12 else { return 0 }
            let clamped = min(1.0, max(-1.0, dot / len))
            let sign = (ux * vy - uy * vx) < 0 ? -1.0 : 1.0
            return sign * acos(clamped)
        }

        let ux = (x1p - cxp) / rx
        let uy = (y1p - cyp) / ry
        let vx = (-x1p - cxp) / rx
        let vy = (-y1p - cyp) / ry

        let theta1 = vecAngle(1, 0, ux, uy)
        var dTheta = vecAngle(ux, uy, vx, vy)
        if !sweep && dTheta > 0 {
            dTheta -= 2.0 * .pi
        } else if sweep && dTheta < 0 {
            dTheta += 2.0 * .pi
        }

        guard theta1.isFinite, dTheta.isFinite, cx.isFinite, cy.isFinite, rx.isFinite, ry.isFinite else {
            path.addLine(to: p2)
            return
        }
        let segments = max(1, min(64, Int(ceil(abs(dTheta) / (.pi * 0.5)))))
        let delta = dTheta / Double(segments)
        let alpha = (4.0 / 3.0) * tan(delta * 0.25)

        var angle = theta1
        for _ in 0..<segments {
            let nextAngle = angle + delta
            let cosA = cos(angle), sinA = sin(angle)
            let cosB = cos(nextAngle), sinB = sin(nextAngle)

            let e1x = cosA - alpha * sinA
            let e1y = sinA + alpha * cosA
            let e2x = cosB + alpha * sinB
            let e2y = sinB - alpha * cosB

            func mapPoint(_ px: Double, _ py: Double) -> CGPoint {
                let x = cosPhi * (rx * px) - sinPhi * (ry * py) + cx
                let y = sinPhi * (rx * px) + cosPhi * (ry * py) + cy
                return CGPoint(x: x, y: y)
            }

            path.addCurve(
                to: mapPoint(cosB, sinB),
                control1: mapPoint(e1x, e1y),
                control2: mapPoint(e2x, e2y)
            )
            angle = nextAngle
        }
    }

    // MARK: - Minimal W3C Path Tokenizer

    private struct ScannerState {
        let chars: [Character]
        var idx: Int = 0

        init(_ string: String) {
            self.chars = Array(string)
        }

        var isAtEnd: Bool { idx >= chars.count }

        mutating func advance() {
            if idx < chars.count { idx += 1 }
        }

        mutating func skipWhitespaceAndCommas() {
            while idx < chars.count {
                let c = chars[idx]
                if c == " " || c == "\t" || c == "\n" || c == "\r" || c == "," {
                    idx += 1
                } else {
                    break
                }
            }
        }

        func peekCommand() -> Character? {
            guard idx < chars.count else { return nil }
            let c = chars[idx]
            return c.isLetter ? c : nil
        }

        mutating func nextFlag() -> Bool? {
            skipWhitespaceAndCommas()
            guard idx < chars.count else { return nil }
            let c = chars[idx]
            if c == "0" {
                idx += 1
                return false
            }
            if c == "1" {
                idx += 1
                return true
            }
            return nil
        }

        mutating func nextDouble() -> Double? {
            skipWhitespaceAndCommas()
            guard idx < chars.count else { return nil }
            let start = idx
            var sawDot = false
            var sawExp = false

            if chars[idx] == "+" || chars[idx] == "-" {
                idx += 1
            }
            while idx < chars.count {
                let c = chars[idx]
                if c.isASCII && c.isNumber {
                    idx += 1
                } else if c == "." && !sawDot && !sawExp {
                    sawDot = true
                    idx += 1
                } else if (c == "e" || c == "E") && !sawExp {
                    sawExp = true
                    idx += 1
                    if idx < chars.count && (chars[idx] == "+" || chars[idx] == "-") {
                        idx += 1
                    }
                } else {
                    break
                }
            }
            guard idx > start, let value = Double(String(chars[start..<idx])), value.isFinite else { return nil }
            return value
        }
    }
}

/// Reusable SwiftUI `Shape` wrapping any SVG `d` path string and `viewBox`.
public struct PolarSVGShape: Shape {
    private let d: String
    private let viewBox: CGSize

    public init(d: String, viewBox: CGSize = CGSize(width: 24, height: 24)) {
        self.d = d
        self.viewBox = viewBox
    }

    public func path(in rect: CGRect) -> Path {
        PolarSVGPath.path(from: d, in: rect, viewBox: viewBox)
    }
}
