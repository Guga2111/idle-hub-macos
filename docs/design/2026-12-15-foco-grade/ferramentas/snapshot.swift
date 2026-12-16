// Renderiza páginas HTML locais em PNG com o WebKit do sistema (#272).
//
// Uso: snapshot <escala> <saida.png> <largura> <altura> <url-file> [<saida.png> <largura> <altura> <url-file> ...]
// Cada página é carregada num WKWebView fora da tela com o tamanho pedido e salva
// em <escala>x (ex.: 2 para Retina). Sem rede: só URLs file:// são aceitas.
import AppKit
import WebKit

final class Renderer: NSObject, WKNavigationDelegate {
    struct Job { let out: URL; let size: NSSize; let url: URL }
    let scale: CGFloat
    var jobs: [Job]
    let configuration = WKWebViewConfiguration()
    let window: NSWindow

    init(scale: CGFloat, jobs: [Job]) {
        self.scale = scale
        self.jobs = jobs
        window = NSWindow(contentRect: NSRect(x: -10000, y: -10000, width: 100, height: 100),
                          styleMask: [.borderless], backing: .buffered, defer: false)
        super.init()
        configuration.websiteDataStore = .nonPersistent()
    }

    func next() {
        guard let job = jobs.first else { exit(0) }
        guard job.url.isFileURL else { fail("só URLs file:// são aceitas: \(job.url)") }
        // Um WKWebView novo por página: trocar só o fragmento (#...) da mesma URL não
        // dispara didFinish e travaria a fila.
        let web = WKWebView(frame: NSRect(origin: .zero, size: job.size), configuration: configuration)
        web.navigationDelegate = self
        window.contentView = web
        window.setContentSize(job.size)
        web.loadFileURL(job.url, allowingReadAccessTo: job.url.deletingLastPathComponent().deletingLastPathComponent())
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        // Espera fontes e o layout guiado por JS (window.__ready) antes de capturar.
        poll(webView, attempts: 50)
    }

    func poll(_ web: WKWebView, attempts: Int) {
        web.evaluateJavaScript("document.fonts.status === 'loaded' && window.__ready === true") { value, _ in
            if (value as? Bool) == true {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { self.shoot(web) }
            } else if attempts == 0 {
                self.fail("página não ficou pronta: \(web.url?.absoluteString ?? "URL indisponível")")
            } else {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) { self.poll(web, attempts: attempts - 1) }
            }
        }
    }

    func shoot(_ web: WKWebView) {
        let job = jobs.removeFirst()
        let cfg = WKSnapshotConfiguration()
        cfg.rect = NSRect(origin: .zero, size: job.size)
        // Largura do snapshot em pontos = largura × escala: o WebKit rasteriza já nessa
        // resolução, então a imagem 2x sai nítida mesmo num monitor 1x.
        cfg.snapshotWidth = NSNumber(value: Double(job.size.width * self.scale))
        web.takeSnapshot(with: cfg) { image, error in
            guard let image else { self.fail("snapshot falhou: \(String(describing: error))") }
            let px = NSSize(width: job.size.width * self.scale, height: job.size.height * self.scale)
            // O snapshot pode vir com o fator do monitor somado (ex.: 4x num Retina):
            // redesenha num bitmap de tamanho exato para a saída ser determinística.
            // Contexto RGB opaco (sem alfa): o fundo é sempre opaco e o PNG fica bem menor.
            let ctx = CGContext(data: nil, width: Int(px.width), height: Int(px.height), bitsPerComponent: 8,
                                bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
            ctx.interpolationQuality = .high
            var src = NSRect(origin: .zero, size: image.size)
            guard let cg = image.cgImage(forProposedRect: &src, context: nil, hints: nil) else {
                self.fail("imagem sem bitmap")
            }
            ctx.draw(cg, in: CGRect(origin: .zero, size: px))
            let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
            do {
                try rep.representation(using: .png, properties: [:])!.write(to: job.out)
                print("[OK] \(job.out.lastPathComponent) \(Int(px.width))x\(Int(px.height))")
            } catch { self.fail("gravação falhou: \(error)") }
            self.next()
        }
    }

    func fail(_ msg: String) -> Never {
        FileHandle.standardError.write((msg + "\n").data(using: .utf8)!)
        exit(1)
    }
}

let args = Array(CommandLine.arguments.dropFirst())
guard args.count >= 5, (args.count - 1) % 4 == 0, let scale = Double(args[0]) else {
    FileHandle.standardError.write("uso: snapshot <escala> (<saida.png> <largura> <altura> <url>)+\n".data(using: .utf8)!)
    exit(2)
}
var jobs: [Renderer.Job] = []
for i in stride(from: 1, to: args.count, by: 4) {
    jobs.append(.init(out: URL(fileURLWithPath: args[i]),
                      size: NSSize(width: Double(args[i + 1])!, height: Double(args[i + 2])!),
                      url: URL(string: args[i + 3])!))
}
let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
let renderer = Renderer(scale: CGFloat(scale), jobs: jobs)
renderer.next()
app.run()
