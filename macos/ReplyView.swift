import SwiftUI
import WebKit

// A reply is untrusted text. Embed only a complete SVG as an image, never as
// executable HTML. CSS and SVG animations work without enabling scripts.
enum ReplyImage {
    static func document(_ text: String) -> String? {
        guard let start = text.range(of: #"<svg(?:\s|>)"#, options: [.regularExpression, .caseInsensitive]),
              let end = text.range(of: "</svg>", options: [.caseInsensitive], range: start.upperBound..<text.endIndex)
        else { return nil }
        var svg = String(text[start.lowerBound..<end.upperBound])
        if let header = svg.firstIndex(of: ">"), !svg[..<header].contains("xmlns=") {
            svg.insert(contentsOf: " xmlns=\"http://www.w3.org/2000/svg\"", at: svg.index(svg.startIndex, offsetBy: 4))
        }
        let image = Data(svg.utf8).base64EncodedString()
        return """
        <!doctype html><meta charset="utf-8">
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
        <style>body{margin:0}img{display:block;width:100vw;height:100vh;object-fit:contain}</style>
        <img alt="无法显示 SVG，请查看原文" src="data:image/svg+xml;base64,\(image)">
        """
    }
}

private struct SVGDisplay: NSViewRepresentable {
    let document: String

    func makeNSView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.loadHTMLString(document, baseURL: nil)
        return view
    }

    func updateNSView(_ view: WKWebView, context: Context) {}
}

struct ReplyView: View {
    let event: Activity
    @Environment(\.dismiss) private var dismiss
    @State private var showText = false
    @State private var copied = false

    var body: some View {
        let reply = event.reply ?? event.message
        let document = ReplyImage.document(reply)
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("\(event.name) · \(event.title)").font(.title2.bold()).lineLimit(1)
                Spacer()
                if document != nil {
                    Picker("显示方式", selection: $showText) {
                        Text("SVG 图像").tag(false)
                        Text("原文").tag(true)
                    }.pickerStyle(.segmented).labelsHidden().fixedSize()
                }
            }
            if let details = event.details {
                Text(details).font(.callout).foregroundStyle(.secondary).lineLimit(2).textSelection(.enabled)
            }
            if let document, !showText {
                SVGDisplay(document: document).clipShape(RoundedRectangle(cornerRadius: 8))
                Text("只显示 SVG 图像，网页脚本和外部资源已禁用。").font(.caption).foregroundStyle(.secondary)
            } else {
                ScrollView {
                    Text(reply).font(.system(.body, design: .monospaced))
                        .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            HStack {
                Spacer()
                Button(copied ? "已复制" : "复制回复") {
                    NSPasteboard.general.clearContents()
                    copied = NSPasteboard.general.setString(reply, forType: .string)
                }
                Button("完成") { dismiss() }.keyboardShortcut(.defaultAction)
            }
        }.padding(24).frame(width: 700, height: 470)
    }
}
