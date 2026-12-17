# Validação — nova tentativa automática por falta de runner macOS

**Data:** 2026-12-17 · **Branch:** `Guga2111/retry-macos-capacity`  
**Arquivos:** `.github/workflows/retry-macos-capacity.yml`, `scripts/macos-capacity-retry.sh`, `docs/runbooks/release-dmg.md` (seção 8), `.github/workflows/ci.yml` (`bash -n` do script novo).

## Resumo

| Verificação | Resultado |
| --- | --- |
| Decisão com dados reais da API (8 runs/tentativas) | 8/8 como esperado, todos com exit 0 |
| `50124460817` tentativas 1 e 2, `49915354900` tentativa 1, `50119845061` tentativa 1 | `retry` |
| Falha real de build (`49441476896`) e de publicação (`49441993073`) | `skip` |
| CI de PR cancelado por `concurrency` (`50162043585`, deste PR) | `skip` |
| Concurrency com o job server já concluído (mesmos jobs reais, server = `success`) | `skip` |
| Laço até o limite (`gh` e `sleep` simulados) | repete 3→4→5, para na 5ª com `::error` e resumo, exit 1 |
| Erro da API / argumento inválido | exit 1 / exit 2 (nunca vira `skip` silencioso) |
| YAML dos 4 workflows | válido (Ruby Psych; ver "Limitações da validação") |
| `bash -n scripts/macos-capacity-retry.sh` | OK (também passa a rodar no CI) |

## Achado: o aviso "capacity constraints" não prova falta de runner

O brief sugeria aceitar a anotação `not acquired by Runner` **ou** `capacity constraints`. O run `50162043585` (CI deste PR, cancelado por `concurrency` quando o segundo commit chegou) mostra que o aviso `Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.` aparece em **qualquer** job macOS que ficou na fila, inclusive no cancelado por `concurrency`:

```text
154687376952  Verificar server/ (Rust + PostgreSQL 17)                cancelled  runner "GitHub Actions 1000005327"  14 passos
  failure: Canceling since a higher priority waiting request for ci-CI-refs/pull/27/merge exists
  failure: The operation was canceled.
154687377600  Verificar app/ e empacotar .dmg (macOS Apple Silicon)   cancelled  runner ""                          0 passos
  failure: Canceling since a higher priority waiting request for ci-CI-refs/pull/27/merge exists
  notice:  Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.
```

Com a regra do brief, se o job server já tivesse terminado com sucesso, esse cancelamento por `concurrency` seria repetido. Por isso o job só conta como falta de runner com a anotação de falha `not acquired by Runner` (presente em todos os casos reais de falta de capacidade). O caso B abaixo testa exatamente isso.

## Regra de decisão

Repete (`gh run rerun <id> --failed`) somente se:

1. algum job tem `conclusion == "cancelled"`, `runner_name` vazio e anotação contendo `not acquired by Runner`; e
2. todos os outros jobs terminaram em `success`, `skipped` ou `neutral`.

E, no modo `run`, só se o run ainda estiver na tentativa do evento, `completed`, com conclusão `failure`/`cancelled` e `run_attempt < 5`.

## Saída completa

Gerada por `bash validate.sh <stub>` (script no apêndice) a partir da raiz do repositório; exit 0.

```text
## A. Dados reais (gh api, 2026-12-17T21:31Z)

$ scripts/macos-capacity-retry.sh decide 50124460817 1   # esperado: retry (release-v0.3.0)
run=50124460817 attempt=1
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
exit=0

$ scripts/macos-capacity-retry.sh decide 50124460817 2   # esperado: retry (release-v0.3.0)
run=50124460817 attempt=2
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
exit=0

$ scripts/macos-capacity-retry.sh decide 49915354900 1   # esperado: retry (release-v0.2.0)
run=49915354900 attempt=1
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
exit=0

$ scripts/macos-capacity-retry.sh decide 50119845061 1   # esperado: retry (CI-main)
run=50119845061 attempt=1
reason=só falta de runner hospedado (capacidade)
capacity_job=Verificar app/ e empacotar .dmg (macOS Apple Silicon)
decision=retry
exit=0

$ scripts/macos-capacity-retry.sh decide 49441476896 1   # esperado: skip (release-falha-de-build)
run=49441476896 attempt=1
reason=há jobs com falha ou cancelamento que não são falta de runner
blocking_job=Build e empacotamento .dmg (arm64) (failure)
decision=skip
exit=0

$ scripts/macos-capacity-retry.sh decide 49441993073 1   # esperado: skip (release-falha-ao-publicar)
run=49441993073 attempt=1
reason=há jobs com falha ou cancelamento que não são falta de runner
blocking_job=Publicar no GitHub Releases (v0.1.0) (failure)
decision=skip
exit=0

$ scripts/macos-capacity-retry.sh decide 50162043585 1   # esperado: skip (CI-PR-cancelado-por-concurrency)
run=50162043585 attempt=1
reason=há jobs com falha ou cancelamento que não são falta de runner
blocking_job=Verificar server/ (Rust + PostgreSQL 17) (cancelled)
blocking_job=Verificar app/ e empacotar .dmg (macOS Apple Silicon) (cancelled)
decision=skip
exit=0

$ scripts/macos-capacity-retry.sh decide 49915354900 2   # esperado: skip (release-v0.2.0-sucesso)
run=49915354900 attempt=2
reason=nenhum job cancelado por falta de runner macOS
decision=skip
exit=0

falhas_dados_reais=0

## B. Concurrency com o job server já concluído (jobs reais de 50162043585 com server trocado para success)
$ PATH=stub:$PATH scripts/macos-capacity-retry.sh decide 1 1   # esperado: skip
run=1 attempt=1
reason=há jobs com falha ou cancelamento que não são falta de runner
blocking_job=Verificar app/ e empacotar .dmg (macOS Apple Silicon) (cancelled)
decision=skip
exit=0

## C. Laço até o limite (jobs reais de 50124460817/1; gh e sleep simulados; começa na tentativa 3)
run=1 attempt=3
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
Falta de runner macOS na tentativa 3; nova tentativa em 300s.
run=1 attempt=4
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
Falta de runner macOS na tentativa 4; nova tentativa em 300s.
run=1 attempt=5
reason=só falta de runner hospedado (capacidade)
capacity_job=Build e empacotamento .dmg (arm64)
decision=retry
::error title=Sem runner macOS após 5 tentativas::Release macOS DMG: a release v0.3.0 NÃO foi publicada; o job macOS não conseguiu runner hospedado em 5 tentativas. Rode à mão quando a fila esvaziar: gh run rerun 1 --failed
exit=1
-- chamadas (sem as leituras de jobs/anotações):
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
sleep 300
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
gh run rerun 1 --failed --repo o/r
sleep 60
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
sleep 300
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
gh run rerun 1 --failed --repo o/r
sleep 60
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
gh api repos/o/r/actions/runs/1 --jq {name, status, conclusion, run_attempt, event, head_branch, html_url}
-- $GITHUB_STEP_SUMMARY:
- Tentativa 3 de [1](https://example.invalid/run) sem runner macOS: repetida com `gh run rerun 1 --failed`.
- Tentativa 4 de [1](https://example.invalid/run) sem runner macOS: repetida com `gh run rerun 1 --failed`.
### Release macOS DMG: limite de 5 tentativas atingido

O run [1](https://example.invalid/run) falhou 5 vezes só por falta de runner macOS (Apple Silicon) hospedado.
Jobs sem runner: Build e empacotamento .dmg (arm64).

Rode à mão quando a fila esvaziar (veja docs/runbooks/release-dmg.md):

```sh
gh run rerun 1 --failed
```

## D. Erros da API e argumentos
$ scripts/macos-capacity-retry.sh decide 50124460817 9   # tentativa inexistente
gh: Not Found (HTTP 404)
exit=1
$ scripts/macos-capacity-retry.sh decide x 1
erro: run_id e run_attempt precisam ser números
exit=2
```

## Limitações da validação

- **actionlint:** não está instalado nesta máquina e o download do binário foi bloqueado pela política de permissões da sessão. O PyYAML também não está instalado em nenhum Python local; o YAML foi validado com o parser da biblioteca padrão do Ruby (`ruby -ryaml`, Psych), que carregou os 4 workflows sem erro, conferindo `on.workflow_run`, `permissions`, `concurrency` e o `if` do job.
- **Rerun real não foi exercitado:** o modo `run` só foi testado com `gh` e `sleep` simulados (caso C) e nos caminhos que não repetem nada (run já em outra tentativa, falha real). Nenhum run real foi repetido nesta validação.
- **Só vale depois do merge:** `workflow_run` usa a versão do workflow da branch padrão; o workflow só passa a agir depois do merge na `main`, e a primeira prova em produção será a próxima falta de runner macOS no CI ou numa release.
- **Encadeamento de `workflow_run` após rerun com `GITHUB_TOKEN`:** não documentado com clareza pelo GitHub. O laço inteiro roda num único job para não depender disso; se o GitHub disparar um novo evento, ele cai no mesmo grupo de `concurrency` e sai sem repetir ao ver que a tentativa mudou.

## Apêndice — reprodução

Fixtures do stub (copiadas da API real):

```sh
R=Guga2111/idle-hub-macos; export STUB_DIR=<pasta do stub>; S=$STUB_DIR; mkdir -p "$S/bin"
gh api "repos/$R/actions/runs/50124460817/attempts/1/jobs?per_page=100" > $S/jobs-capacity.json
gh api "repos/$R/check-runs/154554990622/annotations" > $S/ann-154554990622.json
gh api "repos/$R/actions/runs/50162043585/attempts/1/jobs?per_page=100" \
  | jq '.jobs |= map(if .name|startswith("Verificar server") then .conclusion="success" else . end)' \
  > $S/jobs-concurrency-server-ok.json
gh api "repos/$R/check-runs/154687377600/annotations" > $S/ann-154687377600.json
```

Stub `$S/bin/gh` (responde a partir das fixtures; `run rerun` incrementa a tentativa) e `$S/bin/sleep` (só registra a chamada):

```bash
#!/usr/bin/env bash
S=${STUB_DIR:?}
echo "gh $*" >> $S/calls.log
if [[ $1 == run && $2 == rerun ]]; then echo $(( $(cat $S/attempt) + 1 )) > $S/attempt; exit 0; fi
shift; jqexpr=.; path=
while (($#)); do case $1 in --jq) jqexpr=$2; shift 2;; --paginate) shift;; *) path=$1; shift;; esac; done
case $path in
  */attempts/*/jobs*) jq -c "$jqexpr" $S/jobs.json ;;
  */check-runs/*/annotations*) id=${path#*check-runs/}; id=${id%%/*}; jq -r "$jqexpr" $S/ann-$id.json ;;
  */actions/runs/*) jq -nc --argjson a "$(cat $S/attempt)" '{name:"Release macOS DMG",status:"completed",conclusion:"failure",run_attempt:$a,event:"push",head_branch:"v0.3.0",html_url:"https://example.invalid/run"}' | jq -c "$jqexpr" ;;
esac
```

```sh
printf '#!/bin/sh
echo "sleep $*" >> %s/calls.log
' "$S" > "$S/bin/sleep"
```

Depois de `chmod +x "$S"/bin/*`, rodar `bash validate.sh "$S"` a partir da raiz do repositório. `validate.sh`:

```bash
#!/usr/bin/env bash
# Uso: validate.sh <stub_dir> (roda a partir da raiz do repositório)
S=$1
echo "## A. Dados reais (gh api, $(date -u +%Y-%m-%dT%H:%MZ))"
fail=0
while read -r run attempt expected note; do
  echo; echo "\$ scripts/macos-capacity-retry.sh decide $run $attempt   # esperado: $expected ($note)"
  out=$(scripts/macos-capacity-retry.sh decide "$run" "$attempt" 2>&1); rc=$?
  echo "$out"; echo "exit=$rc"
  [[ $rc == 0 && $(tail -1 <<<"$out") == "decision=$expected" ]] || { echo "!! DIVERGE"; fail=1; }
done <<'CASES'
50124460817 1 retry release-v0.3.0
50124460817 2 retry release-v0.3.0
49915354900 1 retry release-v0.2.0
50119845061 1 retry CI-main
49441476896 1 skip release-falha-de-build
49441993073 1 skip release-falha-ao-publicar
50162043585 1 skip CI-PR-cancelado-por-concurrency
49915354900 2 skip release-v0.2.0-sucesso
CASES
echo; echo "falhas_dados_reais=$fail"

echo; echo "## B. Concurrency com o job server já concluído (jobs reais de 50162043585 com server trocado para success)"
cp "$S/jobs-concurrency-server-ok.json" "$S/jobs.json"
echo "\$ PATH=stub:\$PATH scripts/macos-capacity-retry.sh decide 1 1   # esperado: skip"
PATH=$S/bin:$PATH GH_REPO=o/r scripts/macos-capacity-retry.sh decide 1 1; echo "exit=$?"

echo; echo "## C. Laço até o limite (jobs reais de 50124460817/1; gh e sleep simulados; começa na tentativa 3)"
cp "$S/jobs-capacity.json" "$S/jobs.json"; echo 3 > "$S/attempt"; : > "$S/calls.log"; : > "$S/summary.md"
PATH=$S/bin:$PATH GH_REPO=o/r GITHUB_STEP_SUMMARY=$S/summary.md scripts/macos-capacity-retry.sh run 1 3; echo "exit=$?"
echo "-- chamadas (sem as leituras de jobs/anotações):"; awk '!/jobs\?|annotations/' "$S/calls.log"
echo "-- \$GITHUB_STEP_SUMMARY:"; cat "$S/summary.md"

echo; echo "## D. Erros da API e argumentos"
echo "\$ scripts/macos-capacity-retry.sh decide 50124460817 9   # tentativa inexistente"
scripts/macos-capacity-retry.sh decide 50124460817 9 2>&1; echo "exit=$?"
echo "\$ scripts/macos-capacity-retry.sh decide x 1"
scripts/macos-capacity-retry.sh decide x 1 2>&1; echo "exit=$?"
exit $fail
```
