import SwiftUI
import WebKit

// Render in a dedicated, non-persistent web view. Keep styles outside the
// SVG, with no base URL, script bridge, frames or external resources.
enum ReplyImage {
    static func html(_ text: String) -> String? {
        if let start = text.range(of: #"```html\s+"#, options: [.regularExpression, .caseInsensitive]),
           let end = text.range(of: "```", range: start.upperBound..<text.endIndex) {
            return String(text[start.upperBound..<end.lowerBound])
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        if let start = text.range(of: #"<(?:!doctype\s+html|html|body)(?=\s|>)"#, options: [.regularExpression, .caseInsensitive]),
           let end = text.range(of: "</html>", options: [.caseInsensitive, .backwards])
                ?? text.range(of: "</body>", options: [.caseInsensitive, .backwards]),
           start.lowerBound < end.lowerBound {
            return String(text[start.lowerBound..<end.upperBound])
        }
        return nil
    }

    // Read a single local drawing linked by the assistant, only underneath the
    // conversation's project. Never navigate a file: URL in WebKit.
    static func linked(_ text: String, project: String?) -> String? {
        guard let project, project.hasPrefix("/"), project != "/",
              let link = text.range(of: #"\]\([^()\r\n]+\.(?:svg|html?)\)"#, options: [.regularExpression, .caseInsensitive]) else { return nil }
        let raw = String(text[link].dropFirst(2).dropLast())
        guard let path = raw.removingPercentEncoding, !path.contains("\0"), !path.contains("://"),
              !path.hasPrefix("//"), !path.split(separator: "/").contains(where: { $0.hasPrefix(".") && $0 != "." }) else { return nil }
        let base = URL(fileURLWithPath: project, isDirectory: true).standardizedFileURL
        let root = base.resolvingSymlinksInPath().path
        let file = URL(fileURLWithPath: path, relativeTo: base).standardizedFileURL
        let resolved = file.resolvingSymlinksInPath().path
        guard root != "/", resolved.hasPrefix(root + "/"),
              file.path.hasPrefix(base.path + "/"),
              resolved == root + file.path.dropFirst(base.path.count) else { return nil }
        // On macOS even a normal /var temporary project has a symlink above
        // it. Anchor at the project and reject every symlink below that point.
        let directory = open(root, O_RDONLY | O_DIRECTORY | O_CLOEXEC | O_NOFOLLOW)
        guard directory >= 0 else { return nil }
        defer { close(directory) }
        let relative = String(file.path.dropFirst(base.path.count + 1))
        let fd = openat(directory, relative, O_RDONLY | O_NOFOLLOW_ANY | O_NONBLOCK | O_CLOEXEC)
        guard fd >= 0 else { return nil }
        let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? handle.close() }
        var info = stat()
        let limit = 2 * 1024 * 1024
        guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG, info.st_nlink == 1,
              info.st_size > 0, info.st_size <= limit,
              let bytes = try? handle.read(upToCount: limit + 1), bytes.count <= limit,
              let content = String(data: bytes, encoding: .utf8) else { return nil }
        return document(content)
    }

    static func document(_ text: String, play: Bool = false) -> String? {
        if let html = html(text) {
            let scripts = play ? "script-src 'unsafe-inline';" : ""
            return """
            <!doctype html><meta charset="utf-8">
            <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; \(scripts) base-uri 'none'; form-action 'none'; connect-src 'none'; frame-src 'none'; object-src 'none'">
            <meta name="referrer" content="no-referrer">
            \(html)
            """
        }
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

struct DrawingDisplay: NSViewRepresentable {
    final class Coordinator: NSObject, WKNavigationDelegate {
        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
            let url = action.request.url?.absoluteString ?? ""
            decisionHandler(action.targetFrame?.isMainFrame == true && url == "about:blank" ? .allow : .cancel)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }
    var play = false
    let document: String

    func makeNSView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = play
        configuration.preferences.javaScriptCanOpenWindowsAutomatically = false
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.navigationDelegate = context.coordinator
        view.loadHTMLString(document, baseURL: nil)
        return view
    }

    func updateNSView(_ view: WKWebView, context: Context) {}
}

struct TranscriptDrawing: View {
    let text: String
    let project: String?
    @State private var preview: String?

    var body: some View {
        Group {
            if let preview {
                DrawingDisplay(document: preview).id(preview).frame(height: 265).clipShape(RoundedRectangle(cornerRadius: 8))
            } else { Color.clear.frame(height: 0) }
        }.task(id: text) {
            let message = text, folder = project
            let document = await Task.detached(priority: .utility) {
                ReplyImage.document(message) ?? ReplyImage.linked(message, project: folder)
            }.value
            if !Task.isCancelled { preview = document }
        }
    }
}

struct ReplyView: View {
    let event: Activity
    @Environment(\.dismiss) private var dismiss
    @State private var showText = false
    @State private var play = false
    @State private var copied = false

    var body: some View {
        let reply = event.reply ?? event.message
        let document = ReplyImage.document(reply, play: play)
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("\(event.name) · \(event.title)").font(.title2.bold()).lineLimit(1)
                Spacer()
                if document != nil {
                    Picker("显示方式", selection: $showText) {
                        Text("绘图预览").tag(false)
                        Text("原文").tag(true)
                    }.pickerStyle(.segmented).labelsHidden().fixedSize()
                }
            }
            if let details = event.details {
                Text(details).font(.callout).foregroundStyle(.secondary).lineLimit(2).textSelection(.enabled)
            }
            if let document, !showText {
                DrawingDisplay(play: play, document: document).id(play).clipShape(RoundedRectangle(cornerRadius: 8))
                HStack {
                    Text("仅显示内嵌资源。").font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if ReplyImage.html(reply) != nil, reply.localizedCaseInsensitiveContains("<script") {
                        Toggle("允许本次预览运行内联动画脚本", isOn: $play).toggleStyle(.checkbox)
                    }
                }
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
