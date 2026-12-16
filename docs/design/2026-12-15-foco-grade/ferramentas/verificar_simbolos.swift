// Confere que cada SF Symbol citado em especificacao.md existe neste macOS (#273).
// Uso: swift ferramentas/verificar_simbolos.swift especificacao.md
import AppKit

let path = CommandLine.arguments.dropFirst().first ?? "especificacao.md"
guard let md = try? String(contentsOfFile: path, encoding: .utf8) else {
    FileHandle.standardError.write("não li \(path)\n".data(using: .utf8)!); exit(2)
}
// Símbolos aparecem como `sf:nome.do.simbolo` no texto.
let regex = try! NSRegularExpression(pattern: "`sf:([a-z0-9.]+)`")
let nomes = Set(regex.matches(in: md, range: NSRange(md.startIndex..., in: md)).map {
    String(md[Range($0.range(at: 1), in: md)!])
}).sorted()
var faltando: [String] = []
for nome in nomes where NSImage(systemSymbolName: nome, accessibilityDescription: nil) == nil {
    faltando.append(nome)
}
print("símbolos citados: \(nomes.count); ausentes: \(faltando.count)")
for n in faltando { print(" - \(n)") }
exit(faltando.isEmpty ? 0 : 1)
