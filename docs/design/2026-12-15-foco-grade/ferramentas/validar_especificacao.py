#!/usr/bin/env python3
"""Valida a especificação #273 a partir de tokens.json (fonte única dos valores).

Verifica:
  1. contraste WCAG 2.x de cada par declarado, nos temas claro e escuro
     (texto >= 4,5:1; elementos não textuais >= 3:1), compondo os fundos translúcidos;
  2. texto branco sobre cada cor da paleta de monogramas (>= 4,5:1) e o índice
     da paleta dos jogos de teste;
  3. que fonte/mockup.css e fonte/mockup.js usam exatamente os mesmos valores;
  4. que as tabelas geradas em especificacao.md batem com tokens.json.

Uso:
  python3 -I ferramentas/validar_especificacao.py            # verifica (exit 1 se algo falhar)
  python3 -I ferramentas/validar_especificacao.py --escrever # regrava as tabelas geradas no .md
Só biblioteca padrão; não lê nada fora desta pasta.
"""
import json
import re
import sys
from pathlib import Path

DIR = Path(__file__).resolve().parent.parent
TOKENS = DIR / "tokens.json"
CSS = DIR / "fonte" / "mockup.css"
JS = DIR / "fonte" / "mockup.js"
SPEC = DIR / "especificacao.md"
TEMAS = ("claro", "escuro")


def hex_rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i : i + 2], 16) / 255 for i in (0, 2, 4))


def resolve(tokens, nome, tema, _vistos=()):
    """Devolve (rgb, alfa) de um token ou valor literal."""
    valor = tokens[nome][tema] if nome in tokens else nome
    cor, _, alfa = valor.partition("/")
    alfa = float(alfa) if alfa else 1.0
    m = re.fullmatch(r"\{([a-z-]+)\}", cor)
    if m:
        if m.group(1) in _vistos:
            raise ValueError(f"referência circular em {nome}")
        rgb, a0 = resolve(tokens, m.group(1), tema, _vistos + (nome,))
        return rgb, a0 * alfa
    return hex_rgb(cor), alfa


def over(fg, a, bg):
    return tuple(f * a + b * (1 - a) for f, b in zip(fg, bg))


def pilha(tokens, camadas, tema):
    rgb, a = resolve(tokens, camadas[0], tema)
    if a != 1.0:
        raise ValueError(f"a primeira camada de {camadas} precisa ser opaca")
    for c in camadas[1:]:
        f, a = resolve(tokens, c, tema)
        rgb = over(f, a, rgb)
    return rgb


def lum(rgb):
    lin = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in rgb]
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]


def contraste(a, b):
    x, y = sorted((lum(a), lum(b)), reverse=True)
    return (x + 0.05) / (y + 0.05)


def razao(tokens, fg, camadas, tema):
    fundo = pilha(tokens, camadas, tema)
    cor, alfa = resolve(tokens, fg, tema)
    return contraste(over(cor, alfa, fundo), fundo)


def num(x, casas=2):
    return f"{x:.{casas}f}".replace(".", ",")


def rgba_css(rgb, a):
    return tuple(round(c * 255) for c in rgb) + (round(a, 3),)


def css_vars(bloco):
    css = CSS.read_text()
    m = re.search(r"^\.%s \{(.*?)^\}" % bloco, css, re.S | re.M)
    out = {}
    for nome, valor in re.findall(r"(--[a-z0-9-]+):\s*([^;]+);", m.group(1)):
        valor = valor.strip()
        if valor.startswith("#") and len(valor) == 7:
            out[nome] = rgba_css(hex_rgb(valor), 1.0)
        elif mm := re.fullmatch(r"rgba\(([\d.]+),\s*([\d.]+),\s*([\d.]+),\s*([\d.]+)\)", valor):
            r, g, b, a = (float(v) for v in mm.groups())
            out[nome] = (round(r), round(g), round(b), round(a, 3))
    return out


def tabela_cores(dados):
    linhas = ["| Token | Claro | Escuro | Consumidores |", "| --- | --- | --- | --- |"]
    for nome, t in dados["cores"].items():
        linhas.append(f"| `{nome}` | `{t['claro']}` | `{t['escuro']}` | {t['consumidores']} |")
    linhas.append("")
    linhas.append("Monogramas (texto `#ffffff`, índice = soma dos bytes UTF-8 do domínio mod 8):")
    linhas.append("")
    linhas.append("| Índice | Nome | Cor | Contraste do texto branco |")
    linhas.append("| --- | --- | --- | --- |")
    for i, p in enumerate(dados["monogramas"]["paleta"]):
        r = contraste((1, 1, 1), hex_rgb(p["cor"]))
        ex = f" — {p['exemplo']}" if "exemplo" in p else ""
        linhas.append(f"| {i} | {p['nome']}{ex} | `{p['cor']}` | {num(r)}:1 |")
    return "\n".join(linhas)


def tabela_contraste(resultados):
    linhas = [
        "| Frente | Fundo (camadas) | Mínimo | Claro | Escuro | Uso |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for fg, camadas, minimo, uso, r in resultados:
        ok = all(v >= minimo for v in r.values()) if minimo else True
        marca = "" if ok else " **FALHA**"
        mn = f"{num(minimo, 1)}:1" if minimo else "—"
        linhas.append(
            f"| `{fg}` | {' + '.join(f'`{c}`' for c in camadas)} | {mn} | {num(r['claro'])} | {num(r['escuro'])}{marca} | {uso} |"
        )
    return "\n".join(linhas)


def bloco(md, nome, conteudo=None):
    ini, fim = f"<!-- gerado:{nome} -->", f"<!-- /gerado:{nome} -->"
    padrao = re.compile(re.escape(ini) + r"\n(.*?)\n?" + re.escape(fim), re.S)
    m = padrao.search(md)
    if not m:
        raise SystemExit(f"marcadores {ini} … {fim} não encontrados em {SPEC.name}")
    if conteudo is None:
        return m.group(1).strip()
    return md[: m.start()] + f"{ini}\n{conteudo}\n{fim}" + md[m.end() :]


def main():
    escrever = "--escrever" in sys.argv[1:]
    dados = json.loads(TOKENS.read_text())
    tokens = dados["cores"]
    falhas = []

    # 1. Contraste
    resultados = []
    for par in dados["contraste"]:
        for camadas in par["bgs"]:
            r = {t: razao(tokens, par["fg"], camadas, t) for t in TEMAS}
            resultados.append((par["fg"], camadas, par["min"], par["uso"], r))
            for t, v in r.items():
                if v < par["min"]:
                    falhas.append(f"contraste {par['fg']} sobre {'+'.join(camadas)} ({t}): {v:.2f} < {par['min']}")
    info = []
    for par in dados["informativo"]:
        for camadas in par["bgs"]:
            nome = par["fg"]
            r = {t: razao(tokens, nome, camadas, t) for t in TEMAS}
            info.append((nome, camadas, None, par["uso"], r))

    # 2. Monogramas
    paleta = dados["monogramas"]["paleta"]
    for p in paleta:
        r = contraste((1, 1, 1), hex_rgb(p["cor"]))
        if r < 4.5:
            falhas.append(f"monograma {p['nome']} {p['cor']}: {r:.2f} < 4.5")
    js = JS.read_text()
    jogos = re.findall(r'color: "(#[0-9a-f]{6})", host: "([^"]+)"', js)
    if not jogos:
        falhas.append("mockup.js: nenhum jogo de teste com color/host encontrado")
    for cor, host in jogos:
        esperado = paleta[sum(host.encode()) % len(paleta)]["cor"]
        if cor != esperado:
            falhas.append(f"mockup.js: monograma de {host} é {cor}, a regra da paleta dá {esperado}")

    # 3. CSS do mockup
    for tema, sel in (("claro", "light"), ("escuro", "dark")):
        vars_css = css_vars(sel)
        for nome, t in tokens.items():
            if not t.get("css"):
                continue
            rgb, a = resolve(tokens, nome, tema)
            esperado = rgba_css(rgb, a)
            achado = vars_css.get(t["css"])
            if achado != esperado:
                falhas.append(f"mockup.css .{sel} {t['css']} = {achado}, tokens.json {nome} = {esperado}")

    # 4. Tabelas geradas
    gerado = {"cores": tabela_cores(dados), "contraste": tabela_contraste(resultados + info)}
    md = SPEC.read_text()
    if escrever:
        for nome, conteudo in gerado.items():
            md = bloco(md, nome, conteudo)
        SPEC.write_text(md)
        print(f"tabelas regravadas em {SPEC.name}")
    else:
        for nome, conteudo in gerado.items():
            if bloco(md, nome) != conteudo:
                falhas.append(f"{SPEC.name}: bloco gerado:{nome} desatualizado (rode com --escrever)")

    pares = len(resultados)
    menor = {t: min((r[t] / m, fg, "+".join(c), r[t]) for fg, c, m, _, r in resultados) for t in TEMAS}
    print(f"pares de contraste: {pares} × 2 temas; monogramas: {len(paleta)}; tokens: {len(tokens)}")
    for t in TEMAS:
        _, fg, c, v = menor[t]
        print(f"menor folga ({t}): {fg} sobre {c} = {v:.2f}:1")
    if falhas:
        print("\nFALHAS:")
        for f in falhas:
            print(" -", f)
        return 1
    print("OK: contraste, monogramas, mockup.css/js e tabelas do .md conferem com tokens.json")
    return 0


if __name__ == "__main__":
    sys.exit(main())
