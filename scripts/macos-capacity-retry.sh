#!/usr/bin/env bash
# Repete automaticamente um run do GitHub Actions que falhou SÓ porque o job
# macOS (Apple Silicon) não conseguiu runner hospedado (anotação "The job was not
# acquired by Runner of type hosted even after multiple attempts"). Qualquer
# outra falha ou cancelamento não é repetido.
#
# Uso:
#   scripts/macos-capacity-retry.sh decide <run_id> <run_attempt>
#       Só lê a API e imprime o diagnóstico; a última linha é
#       "decision=retry" ou "decision=skip". Sai com 0 nos dois casos e com
#       código diferente de zero apenas se a API falhar.
#   scripts/macos-capacity-retry.sh run <run_id> <run_attempt>
#       Usado por .github/workflows/retry-macos-capacity.yml: decide, espera,
#       chama `gh run rerun <run_id> --failed`, aguarda a nova tentativa terminar
#       e decide de novo, até MAX_ATTEMPTS tentativas do run.
#
# Requer `gh` autenticado e `jq`. O repositório vem de GH_REPO (no workflow) ou
# do remoto do checkout local.
set -euo pipefail

MAX_ATTEMPTS=5          # tentativas totais do run (a original + 4 repetições)
WAIT_BEFORE_RERUN=300   # segundos de espera antes de cada repetição
POLL_INTERVAL=60        # segundos entre consultas enquanto a nova tentativa roda
# Só a anotação de falha "not acquired by Runner" prova que o job nunca achou
# runner. O aviso "Due to capacity constraints ..." aparece em qualquer job macOS
# que ficou na fila, inclusive nos cancelados por `concurrency` (run 50162043585),
# e por isso não basta.
CAPACITY_PATTERN='not acquired by Runner'

die() { echo "erro: $*" >&2; exit 2; }

usage() {
  sed -n '7,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2
  exit 2
}

repo() {
  if [[ -n "${GH_REPO:-}" ]]; then
    printf '%s\n' "$GH_REPO"
  else
    gh repo view --json nameWithOwner --jq .nameWithOwner
  fi
}

# Estado atual do run (última tentativa).
run_state() {
  gh api "repos/${REPO}/actions/runs/$1" \
    --jq '{name, status, conclusion, run_attempt, event, head_branch, html_url}'
}

# Jobs de uma tentativa, com as mensagens de anotação dos jobs que parecem não
# ter começado (cancelados sem runner). Só esses precisam da consulta extra.
jobs_with_annotations() {
  # Bash desliga `set -e` dentro de $(...): cada falha da API é verificada à
  # mão para não virar uma lista vazia (e um "skip" silencioso).
  local run_id=$1 attempt=$2 jobs job_ids job_id annotations
  jobs=$(gh api --paginate \
    "repos/${REPO}/actions/runs/${run_id}/attempts/${attempt}/jobs?per_page=100" \
    --jq '.jobs[] | {id, name, status, conclusion, runner_name}' | jq -s '.') || return 1
  [[ $(jq length <<<"$jobs") -gt 0 ]] || { echo "erro: run ${run_id} tentativa ${attempt} sem jobs" >&2; return 1; }
  job_ids=$(jq -r '.[] | select(.conclusion == "cancelled" and ((.runner_name // "") == "")) | .id' <<<"$jobs") || return 1
  for job_id in $job_ids; do
    annotations=$(gh api --paginate "repos/${REPO}/check-runs/${job_id}/annotations?per_page=100" \
      --jq '.[].message' | jq -R . | jq -s '.') || return 1
    jobs=$(jq --argjson id "$job_id" --argjson ann "$annotations" \
      'map(if .id == $id then . + {annotations: $ann} else . end)' <<<"$jobs") || return 1
  done
  printf '%s\n' "$jobs"
}

# Decisão pura sobre a lista de jobs (stdin). Repetir só quando:
#   - existe pelo menos um job "sem runner": cancelled, runner_name vazio e
#     anotação "not acquired by Runner"; e
#   - todos os outros jobs terminaram em success, skipped ou neutral.
# Um job com failure/timed_out, um cancelado que chegou a rodar (concurrency ou
# cancelamento manual) ou um cancelado sem a anotação bloqueia a repetição.
classify() {
  jq --arg pattern "$CAPACITY_PATTERN" '
    def capacity:
      .conclusion == "cancelled"
      and ((.runner_name // "") == "")
      and any((.annotations // [])[]; test($pattern; "i"));
    def harmless: .conclusion as $c | ["success", "skipped", "neutral"] | index($c) != null;
    (map(select(capacity) | .name)) as $capacity
    | (map(select((capacity | not) and (harmless | not)) | "\(.name) (\(.conclusion // .status))")) as $blocking
    | {
        decision: (if ($capacity | length) > 0 and ($blocking | length) == 0 then "retry" else "skip" end),
        reason: (
          if ($blocking | length) > 0 then "há jobs com falha ou cancelamento que não são falta de runner"
          elif ($capacity | length) == 0 then "nenhum job cancelado por falta de runner macOS"
          else "só falta de runner hospedado (capacidade)" end),
        capacity_jobs: $capacity,
        blocking_jobs: $blocking
      }'
}

decide_json() {
  jobs_with_annotations "$1" "$2" | classify
}

print_decision() {
  local run_id=$1 attempt=$2 verdict=$3
  echo "run=${run_id} attempt=${attempt}"
  jq -r '"reason=\(.reason)",
         (.capacity_jobs[] | "capacity_job=\(.)"),
         (.blocking_jobs[] | "blocking_job=\(.)"),
         "decision=\(.decision)"' <<<"$verdict"
}

summary() {
  printf '%s\n' "$@" >>"${GITHUB_STEP_SUMMARY:-/dev/stderr}"
}

cmd_decide() {
  local run_id=$1 attempt=$2 verdict
  verdict=$(decide_json "$run_id" "$attempt")
  print_decision "$run_id" "$attempt" "$verdict"
}

cmd_run() {
  local run_id=$1 attempt=$2 state verdict name url
  while true; do
    state=$(run_state "$run_id")
    name=$(jq -r .name <<<"$state")
    url=$(jq -r .html_url <<<"$state")

    # Outra tentativa já começou (rerun manual ou outra execução deste
    # workflow): ela é quem decide agora.
    if [[ $(jq -r .run_attempt <<<"$state") != "$attempt" || $(jq -r .status <<<"$state") != completed ]]; then
      summary "Run [${run_id}](${url}) já está na tentativa $(jq -r .run_attempt <<<"$state") ($(jq -r .status <<<"$state")); nada a fazer pela tentativa ${attempt}."
      return 0
    fi
    case $(jq -r .conclusion <<<"$state") in
      failure | cancelled) ;;
      *)
        summary "Run [${run_id}](${url}) terminou a tentativa ${attempt} com \`$(jq -r .conclusion <<<"$state")\`; nada a repetir."
        return 0
        ;;
    esac

    verdict=$(decide_json "$run_id" "$attempt")
    print_decision "$run_id" "$attempt" "$verdict"
    if [[ $(jq -r .decision <<<"$verdict") != retry ]]; then
      summary "### ${name}: sem nova tentativa automática" "" \
        "Run [${run_id}](${url}), tentativa ${attempt}: $(jq -r .reason <<<"$verdict")." \
        "$(jq -r '.blocking_jobs[] | "- `\(.)`"' <<<"$verdict")"
      return 0
    fi

    if ((attempt >= MAX_ATTEMPTS)); then
      local impact=""
      if [[ $name == "Release macOS DMG" ]]; then
        impact="a release $(jq -r .head_branch <<<"$state") NÃO foi publicada; "
      fi
      echo "::error title=Sem runner macOS após ${attempt} tentativas::${name}: ${impact}o job macOS não conseguiu runner hospedado em ${attempt} tentativas. Rode à mão quando a fila esvaziar: gh run rerun ${run_id} --failed"
      summary "### ${name}: limite de ${MAX_ATTEMPTS} tentativas atingido" "" \
        "O run [${run_id}](${url}) falhou ${attempt} vezes só por falta de runner macOS (Apple Silicon) hospedado." \
        "Jobs sem runner: $(jq -r '.capacity_jobs | join(", ")' <<<"$verdict")." "" \
        "Rode à mão quando a fila esvaziar (veja docs/runbooks/release-dmg.md):" "" \
        '```sh' "gh run rerun ${run_id} --failed" '```'
      return 1
    fi

    echo "Falta de runner macOS na tentativa ${attempt}; nova tentativa em ${WAIT_BEFORE_RERUN}s."
    sleep "$WAIT_BEFORE_RERUN"
    # Alguém pode ter repetido à mão durante a espera.
    state=$(run_state "$run_id")
    if [[ $(jq -r .run_attempt <<<"$state") != "$attempt" || $(jq -r .status <<<"$state") != completed ]]; then
      summary "Run [${run_id}](${url}) mudou durante a espera (tentativa $(jq -r .run_attempt <<<"$state")); nada a fazer."
      return 0
    fi
    gh run rerun "$run_id" --failed --repo "$REPO"
    summary "- Tentativa ${attempt} de [${run_id}](${url}) sem runner macOS: repetida com \`gh run rerun ${run_id} --failed\`."

    # Aguarda a nova tentativa terminar e decide de novo sobre ela.
    while true; do
      sleep "$POLL_INTERVAL"
      state=$(run_state "$run_id")
      if (($(jq -r .run_attempt <<<"$state") > attempt)) && [[ $(jq -r .status <<<"$state") == completed ]]; then
        break
      fi
    done
    attempt=$(jq -r .run_attempt <<<"$state")
  done
}

command -v gh >/dev/null || die "gh não encontrado"
command -v jq >/dev/null || die "jq não encontrado"
[[ $# -eq 3 ]] || usage
[[ $2 =~ ^[0-9]+$ && $3 =~ ^[0-9]+$ ]] || die "run_id e run_attempt precisam ser números"
REPO=$(repo)

case $1 in
  decide) cmd_decide "$2" "$3" ;;
  run) cmd_run "$2" "$3" ;;
  *) usage ;;
esac
