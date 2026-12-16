#!/usr/bin/env bash
# Renderiza a proposta visual #272 (fonte/mockup.html) em PNG 2x dentro de proposta/.
# Uso: docs/design/2026-12-15-foco-grade/ferramentas/renderizar_mockups.sh
set -euo pipefail

DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$DIR/proposta"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
swiftc -O -module-cache-path "$WORK/module-cache" "$DIR/ferramentas/snapshot.swift" -o "$WORK/snapshot"
mkdir -p "$OUT"

URL="file://$DIR/fonte/mockup.html"
LARGA="w=1240&h=780"
ESTREITA="w=860&h=540"
JOBS=()

# add <arquivo> <largura-do-canvas> <altura-do-canvas> <parametros>
add() { JOBS+=("$OUT/$1" "$2" "$3" "$URL#$4"); }

# Matriz de estados: cada linha sai em tema claro e escuro.
# nome | janela | parâmetros
MATRIX=(
  "01-vazio-larga|L|s=vazio&sb=expandida"
  "02-vazio-estreita|E|s=vazio&sb=expandida"
  "03-foco-expandida-larga|L|s=foco&sb=expandida"
  "04-foco-compacta-larga|L|s=foco&sb=compacta&hover=ev1"
  "05-foco-recolhida-larga|L|s=foco&sb=recolhida"
  "06-foco-expandida-estreita-nome-longo|E|s=foco&sb=expandida&sel=ev1&rowhover=ev2"
  "07-foco-compacta-estreita-reconectando|E|s=foco&sb=compacta&sel=ev3"
  "08-foco-recolhida-estreita-login|E|s=foco&sb=recolhida&sel=ev4"
  "09-grade-2-expandida-larga|L|s=grade&n=2&sb=expandida"
  "10-grade-2-compacta-estreita|E|s=grade&n=2&sb=compacta"
  "11-grade-4-expandida-larga|L|s=grade&n=4&sb=expandida"
  "12-grade-4-compacta-estreita|E|s=grade&n=4&sb=compacta"
  "13-grade-4-expandida-estreita|E|s=grade&n=4&sb=expandida"
)
for row in "${MATRIX[@]}"; do
  IFS='|' read -r name size params <<<"$row"
  if [[ $size == L ]]; then win=$LARGA; cw=1272; ch=812; else win=$ESTREITA; cw=892; ch=572; fi
  add "$name-claro.png" "$cw" "$ch" "$params&$win&t=claro"
  add "$name-escuro.png" "$cw" "$ch" "$params&$win&t=escuro"
done

# Versões anotadas: áreas clicáveis numeradas, atalhos e legenda de estados (+364 pt de legenda; altura extra para a legenda inteira).
add "a1-foco-expandida-larga-anotada-escuro.png" 1636 860 "s=foco&sb=expandida&$LARGA&t=escuro&anno=1"
add "a2-grade-4-expandida-larga-anotada-claro.png" 1636 1040 "s=grade&n=4&sb=expandida&$LARGA&t=claro&anno=1"
add "a3-foco-compacta-estreita-anotada-claro.png" 1256 600 "s=foco&sb=compacta&sel=ev3&hover=ev1&$ESTREITA&t=claro&anno=1"
add "a4-foco-recolhida-larga-anotada-escuro.png" 1636 860 "s=foco&sb=recolhida&$LARGA&t=escuro&anno=1"
add "a5-vazio-larga-anotada-claro.png" 1636 860 "s=vazio&sb=expandida&$LARGA&t=claro&anno=1"

# Barra lateral: antes e depois, e anatomia com medidas.
add "b1-sidebar-antes-depois.png" 1240 640 "s=antes-depois"
add "b2-sidebar-anatomia-claro.png" 840 700 "s=anatomia&sel=ev1&t=claro"
add "b3-sidebar-anatomia-escuro.png" 840 700 "s=anatomia&sel=ev1&t=escuro"

# Folha de estados (#273): componente × estado e sessão × superfície, nos valores de tokens.json.
add "c1-estados-componentes-claro.png" 1740 1100 "s=estados&t=claro"
add "c2-estados-componentes-escuro.png" 1740 1100 "s=estados&t=escuro"

"$WORK/snapshot" 2 "${JOBS[@]}"
