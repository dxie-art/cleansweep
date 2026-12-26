// ui press name [lowest] (name* matches the start) | ui drag x y x y | ui click x y | ui scroll x y lines | ui tree: what a person's mouse and VoiceOver do.
import ApplicationServices
import AppKit
let a = CommandLine.arguments
func post(_ t: CGEventType, _ p: CGPoint) { CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap); usleep(120_000) }
func get(_ e: AXUIElement, _ k: String) -> AnyObject? { var v: AnyObject?; return AXUIElementCopyAttributeValue(e, k as CFString, &v) == .success ? v : nil }
func dump(_ e: AXUIElement, _ depth: Int) {
    let words = ["AXTitle", "AXDescription", "AXValue"].compactMap { k in get(e, k).map { "\($0)" } }.filter { !$0.isEmpty }
    if !words.isEmpty || depth < 2 { print(String(repeating: "  ", count: min(depth, 6)) + "\(get(e, "AXRole") ?? "?" as AnyObject) \(words.joined(separator: " | "))") }
    for c in (get(e, "AXChildren") as? [AXUIElement]) ?? [] where depth < 12 { dump(c, depth + 1) }
}
switch a[1] {
case "click":
    let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!)
    post(.mouseMoved, p); post(.leftMouseDown, p); post(.leftMouseUp, p)
case "press":
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: "art.dxie.cleansweep").first else { print("not running"); exit(1) }
    var found: [CGRect] = []
    func matches(_ s: String?) -> Bool { a[2].hasSuffix("*") ? s?.hasPrefix(a[2].dropLast()) == true : s == a[2] }
    func search(_ e: AXUIElement, _ depth: Int) {
        if ["AXTitle", "AXDescription", "AXValue"].contains(where: { matches(get(e, $0) as? String) }), let p = get(e, "AXPosition"), let s = get(e, "AXSize") {
            var r = CGRect.zero
            AXValueGetValue(p as! AXValue, .cgPoint, &r.origin); AXValueGetValue(s as! AXValue, .cgSize, &r.size); found.append(r)
        }
        for c in (get(e, "AXChildren") as? [AXUIElement]) ?? [] where depth < 14 { search(c, depth + 1) }
    }
    let e = AXUIElementCreateApplication(app.processIdentifier)
    search(e, 0); usleep(500_000); found = []; search(e, 0)
    guard let r = found.min(by: { a.count > 3 ? $0.minY > $1.minY : $0.minY < $1.minY }) else { print("no \(a[2])"); exit(1) }
    print("pressing \(a[2]) at \(Int(r.midX)),\(Int(r.midY))")
    let p = CGPoint(x: r.midX, y: r.midY)
    post(.mouseMoved, p); post(.leftMouseDown, p); post(.leftMouseUp, p)
case "drag":
    let p = CGPoint(x: Double(a[2])!, y: Double(a[3])!), q = CGPoint(x: Double(a[4])!, y: Double(a[5])!)
    post(.mouseMoved, p); post(.leftMouseDown, p)
    for n in 1...10 { let t = Double(n) / 10; post(.leftMouseDragged, CGPoint(x: p.x + (q.x - p.x) * t, y: p.y + (q.y - p.y) * t)) }
    post(.leftMouseUp, q)
case "scroll":
    post(.mouseMoved, CGPoint(x: Double(a[2])!, y: Double(a[3])!))
    for _ in 0..<Int(a[4])! { CGEvent(scrollWheelEvent2Source: nil, units: .line, wheelCount: 1, wheel1: -5, wheel2: 0, wheel3: 0)?.post(tap: .cghidEventTap); usleep(30_000) }
default:
    print("trusted for accessibility: \(AXIsProcessTrusted())")
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: "art.dxie.cleansweep").first else { print("not running"); exit(1) }
    let e = AXUIElementCreateApplication(app.processIdentifier)
    for w in (get(e, "AXWindows") as? [AXUIElement]) ?? [] { _ = get(w, "AXChildren"); usleep(600_000); dump(w, 0) }
}
