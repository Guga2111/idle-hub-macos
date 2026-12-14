#!/usr/bin/env bash
set -euo pipefail

fail() {
    printf '::error::%s\n' "$1" >&2
    exit 1
}

validate_sha() {
    local value="$1"
    local label="$2"
    [[ "$value" =~ ^[a-f0-9]{40}$ ]] || fail "${label} precisa ser um SHA Git completo de 40 caracteres hexadecimais minúsculos"
}

validate_bool() {
    local name="$1"
    local value="$2"
    case "$value" in
        true|false) ;;
        *) fail "${name} precisa ser 'true' ou 'false' (recebido: '${value}')" ;;
    esac
}

validate_url_safe_token() {
    local name="$1"
    local value="$2"
    local min_len="$3"
    [[ -n "$value" ]] || fail "Secret/variável ${name} não configurado"
    [[ "${#value}" -ge "$min_len" ]] || fail "${name} precisa ter pelo menos ${min_len} caracteres"
    [[ "$value" =~ ^[a-zA-Z0-9_-]+$ ]] || fail "${name} deve conter apenas letras ASCII, dígitos, '-' ou '_' (seguro para DATABASE_URL e .env)"
}

validate_no_quotes_or_newlines() {
    local name="$1"
    local value="$2"
    case "$value" in
        *"'"*|*$'\n'*|*$'\r'*) fail "${name} não pode conter aspas simples nem quebras de linha" ;;
    esac
}

build_release() {
    local created_at
    created_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

    local -a build_args=(
        --build-arg "IDLE_HUB_GIT_SHA=${IMAGE_TAG}"
        --label "org.opencontainers.image.revision=${IMAGE_TAG}"
        --label "org.opencontainers.image.created=${created_at}"
        --tag "idle-hub-server:${IMAGE_TAG}"
    )
    if [[ -n "${DOCKER_PLATFORM:-}" ]]; then
        build_args+=(--platform "${DOCKER_PLATFORM}")
    fi
    if [[ -n "${GITHUB_SERVER_URL:-}" && -n "${GITHUB_REPOSITORY:-}" ]]; then
        build_args+=(--label "org.opencontainers.image.source=${GITHUB_SERVER_URL}/${GITHUB_REPOSITORY}")
    fi

    docker build "${build_args[@]}" server

    local revision healthcheck_kind
    revision="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "idle-hub-server:${IMAGE_TAG}")"
    healthcheck_kind="$(docker image inspect --format '{{if .Config.Healthcheck}}{{index .Config.Healthcheck.Test 0}}{{end}}' "idle-hub-server:${IMAGE_TAG}")"
    [[ "$revision" == "$IMAGE_TAG" ]] || fail "A imagem construída não contém o rótulo org.opencontainers.image.revision=${IMAGE_TAG}"
    [[ "$healthcheck_kind" == "CMD" ]] || fail "A imagem construída não contém HEALTHCHECK do tipo CMD"
    printf 'Imagem idle-hub-server:%s construída e verificada.\n' "$IMAGE_TAG"
}

validate_publish_inputs() {
    REMOTE_DIR="${REMOTE_DIR:-projects/idle-hub}"
    IDLE_HUB_HOST_PORT="${IDLE_HUB_HOST_PORT:-3000}"
    IDLE_HUB_COOKIE_SECURE="${IDLE_HUB_COOKIE_SECURE:-true}"
    IDLE_HUB_TRUST_PROXY="${IDLE_HUB_TRUST_PROXY:-true}"
    RUST_LOG="${RUST_LOG:-idle_hub_server=info,tower_http=info}"
    ROLLBACK_COMPATIBLE_PAIR="${ROLLBACK_COMPATIBLE_PAIR:-}"

    [[ "$REMOTE_DIR" =~ ^[a-zA-Z0-9_][a-zA-Z0-9_./-]*$ && "$REMOTE_DIR" != *".."* ]] \
        || fail "REMOTE_DIR precisa ser um caminho relativo seguro à home da VPS"
    [[ "$IDLE_HUB_HOST_PORT" =~ ^[1-9][0-9]{0,4}$ ]] && (( IDLE_HUB_HOST_PORT <= 65535 )) \
        || fail "IDLE_HUB_HOST_PORT precisa ser uma porta fixa entre 1 e 65535"

    [[ -n "${IDLE_HUB_PUBLIC_BASE_URL:-}" ]] || fail "IDLE_HUB_PUBLIC_BASE_URL não configurado"
    IDLE_HUB_PUBLIC_BASE_URL="${IDLE_HUB_PUBLIC_BASE_URL%/}"
    [[ "$IDLE_HUB_PUBLIC_BASE_URL" =~ ^https://[a-zA-Z0-9._:-]+(/[a-zA-Z0-9._/-]*)?$ ]] \
        || fail "IDLE_HUB_PUBLIC_BASE_URL em produção precisa ser uma URL HTTPS válida (ex.: https://idlehub.exemplo.com)"

    validate_bool "IDLE_HUB_COOKIE_SECURE" "$IDLE_HUB_COOKIE_SECURE"
    validate_bool "IDLE_HUB_TRUST_PROXY" "$IDLE_HUB_TRUST_PROXY"
    validate_url_safe_token "POSTGRES_DB" "${POSTGRES_DB:-}" 1
    validate_url_safe_token "POSTGRES_USER" "${POSTGRES_USER:-}" 1
    validate_url_safe_token "POSTGRES_PASSWORD" "${POSTGRES_PASSWORD:-}" 24
    validate_no_quotes_or_newlines "RUST_LOG" "$RUST_LOG"

    [[ "$ROLLBACK_COMPATIBLE_PAIR" =~ ^([a-f0-9]{40}:[a-f0-9]{40})?$ ]] \
        || fail "ROLLBACK_COMPATIBLE_PAIR precisa estar vazio ou no formato <sha_candidato>:<sha_anterior>"
}

upload_release() {
    ssh vps "umask 077 && mkdir -p ~/${REMOTE_DIR}"
    docker save "idle-hub-server:${IMAGE_TAG}" | gzip | ssh vps 'gunzip | docker load'
    scp deploy/docker-compose.yml "vps:${REMOTE_DIR}/docker-compose.next.yml"
}

write_environment() {
    local -a names=(
        IDLE_HUB_IMAGE_TAG
        IDLE_HUB_HOST_PORT
        POSTGRES_DB
        POSTGRES_USER
        POSTGRES_PASSWORD
        IDLE_HUB_PUBLIC_BASE_URL
        IDLE_HUB_COOKIE_SECURE
        IDLE_HUB_TRUST_PROXY
        RUST_LOG
    )
    local IDLE_HUB_IMAGE_TAG="$IMAGE_TAG"
    local name
    for name in "${names[@]}"; do
        validate_no_quotes_or_newlines "$name" "${!name}"
    done

    for name in "${names[@]}"; do
        printf "%s='%s'\n" "$name" "${!name}"
    done | ssh vps "umask 077 && cat > ~/${REMOTE_DIR}/.env.next"
}

restart_stack() {
    ssh vps "IMAGE_TAG=${IMAGE_TAG} REMOTE_DIR=${REMOTE_DIR} IDLE_HUB_HOST_PORT=${IDLE_HUB_HOST_PORT} ROLLBACK_COMPATIBLE_PAIR=${ROLLBACK_COMPATIBLE_PAIR} bash -s" <<'REMOTE'
set -euo pipefail
cd ~/"${REMOTE_DIR}"
trap 'rm -f .env.next docker-compose.next.yml' EXIT

image="idle-hub-server:${IMAGE_TAG}"

next() {
    IDLE_HUB_IMAGE_TAG="$IMAGE_TAG" docker compose --env-file .env.next -f docker-compose.next.yml "$@"
}

image_revision() {
    docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$1"
}

revision_or_unknown() {
    [[ -n "$1" ]] || { printf '<sem referência>'; return 0; }
    local revision
    revision="$(image_revision "$1" 2>/dev/null || true)"
    [[ -n "$revision" ]] || { printf '<sem imagem ou sem rótulo>'; return 0; }
    printf '%s' "$revision"
}

has_healthcheck() {
    [[ "$(docker image inspect --format '{{if .Config.Healthcheck}}{{index .Config.Healthcheck.Test 0}}{{end}}' "$1")" == "CMD" ]]
}

stop_failed_image() {
    if [[ "$(docker container inspect --format '{{.Image}}' idle-hub-server 2>/dev/null || true)" == "$1" ]]; then
        docker container stop idle-hub-server >/dev/null || {
            echo "::error::Não foi possível parar o container idle-hub-server com falha. Verifique a VPS."
            exit 1
        }
    fi
}

rollback_previous() {
    local approved_tag
    [[ "$ROLLBACK_COMPATIBLE_PAIR" == "${IMAGE_TAG}:"* && -n "$previous_id" ]] || return 1
    approved_tag="${ROLLBACK_COMPATIBLE_PAIR#*:}"
    [[ "$approved_tag" != "$IMAGE_TAG" && -f .env && -f docker-compose.yml ]] || return 1
    [[ "$approved_tag" == "$(image_revision "$previous_id")" ]] || return 1
    [[ "$(docker image inspect --format '{{.Id}}' "idle-hub-server:${approved_tag}")" == "$previous_id" ]] || return 1
    has_healthcheck "$previous_id" || return 1

    if ! IDLE_HUB_IMAGE_TAG="$approved_tag" docker compose --env-file .env -f docker-compose.yml \
        up -d --wait --wait-timeout 180 --force-recreate idle-hub-server; then
        stop_failed_image "$previous_id"
        return 1
    fi
    docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck --expect-sha "$approved_tag" >/dev/null
    echo "Rollback automático concluído: versão anterior ${approved_tag} restaurada e saudável."
}

verify_loopback_healthz() {
    local expected_sha="$1"
    docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck --expect-sha "$expected_sha"

    if command -v curl >/dev/null 2>&1; then
        local body
        body="$(curl --fail --silent --show-error --max-time 10 "http://127.0.0.1:${IDLE_HUB_HOST_PORT}/healthz")"
        if [[ "$body" != *'"status":"ok"'* || "$body" != *'"database":"ok"'* || "$body" != *"\"git_sha\":\"${expected_sha}\""* ]]; then
            echo "::error::Resposta inesperada em http://127.0.0.1:${IDLE_HUB_HOST_PORT}/healthz: ${body}"
            return 1
        fi
    fi
}

candidate_id="$(docker image inspect --format '{{.Id}}' "$image")"
if [[ "$(image_revision "$candidate_id")" != "$IMAGE_TAG" ]] || ! has_healthcheck "$candidate_id"; then
    echo "::error::A imagem candidata precisa corresponder ao SHA ${IMAGE_TAG} e conter HEALTHCHECK CMD."
    exit 1
fi

next config -q

previous_id="$(docker image inspect --format '{{.Id}}' idle-hub-server:latest 2>/dev/null || true)"
running_id="$(docker container inspect --format '{{if .State.Running}}{{.Image}}{{end}}' idle-hub-server 2>/dev/null || true)"
if [[ -n "$running_id" && "$running_id" != "$previous_id" ]]; then
    echo "::error::A imagem em execução diverge da tag idle-hub-server:latest. Confira o estado na VPS antes de publicar."
    echo "candidata:  ${candidate_id} (revisão ${IMAGE_TAG})"
    echo "tag latest: ${previous_id:-<tag ausente>} (revisão $(revision_or_unknown "$previous_id"))"
    echo "executando: ${running_id:-<container sem imagem em execução>} (revisão $(revision_or_unknown "$running_id"))"
    exit 1
fi

echo "Garantindo PostgreSQL (idle-hub-postgres) saudável..."
next up -d --wait --wait-timeout 120 idle-hub-postgres

echo "Publicando idle-hub-server ${IMAGE_TAG} e aguardando prontidão..."
if ! next up -d --wait --wait-timeout 180 --force-recreate idle-hub-server || ! verify_loopback_healthz "$IMAGE_TAG"; then
    echo "::error::idle-hub-server ${IMAGE_TAG} não ficou pronto ou divergiu no /healthz."
    next logs --tail 100 idle-hub-server || true
    stop_failed_image "$candidate_id"
    if ! rollback_previous; then
        echo "::error::Rollback automático indisponível ou falhou. Siga docs/runbooks/deploy-vps.md antes de novas publicações."
    fi
    exit 1
fi

if [[ -n "$previous_id" && "$previous_id" != "$candidate_id" ]]; then
    docker tag "$previous_id" idle-hub-server:previous
    previous_rev="$(revision_or_unknown "$previous_id")"
    printf '%s\n' "$previous_rev" > .previous-sha
fi

chmod 600 .env.next
mv .env.next .env
mv docker-compose.next.yml docker-compose.yml
docker tag "$candidate_id" idle-hub-server:latest
printf '%s\n' "$IMAGE_TAG" > .current-sha
printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$IMAGE_TAG" >> deploy-history.log
echo "idle-hub-server ${IMAGE_TAG} publicado e validado em loopback."
REMOTE
}

publish_release() {
    validate_publish_inputs
    upload_release
    write_environment
    restart_stack
}

verify_https_release() {
    [[ -n "${IDLE_HUB_PUBLIC_BASE_URL:-}" ]] || fail "IDLE_HUB_PUBLIC_BASE_URL não configurado"
    local base_url="${IDLE_HUB_PUBLIC_BASE_URL%/}"
    [[ "$base_url" =~ ^https://[a-zA-Z0-9._:-]+(/[a-zA-Z0-9._/-]*)?$ ]] \
        || fail "IDLE_HUB_PUBLIC_BASE_URL precisa ser uma URL HTTPS válida"

    local health_url="${base_url}/healthz"
    local attempt=1
    local max_attempts=6
    local response=""

    while (( attempt <= max_attempts )); do
        if response="$(curl --fail --silent --show-error --max-time 15 "$health_url")"; then
            if RESPONSE_JSON="$response" EXPECTED_SHA="$IMAGE_TAG" python3 - <<'PY'
import json
import os
import sys

payload = json.loads(os.environ["RESPONSE_JSON"])
expected_sha = os.environ["EXPECTED_SHA"]
errors = []
if payload.get("status") != "ok":
    errors.append(f"status={payload.get('status')!r}")
if payload.get("service") != "idle-hub-server":
    errors.append(f"service={payload.get('service')!r}")
if payload.get("database") != "ok":
    errors.append(f"database={payload.get('database')!r}")
if payload.get("git_sha") != expected_sha:
    errors.append(f"git_sha={payload.get('git_sha')!r} (esperado {expected_sha!r})")
if errors:
    print("Falha na validação de /healthz: " + ", ".join(errors), file=sys.stderr)
    sys.exit(1)
print(json.dumps(payload, ensure_ascii=False))
PY
            then
                if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
                    {
                        printf '## Deploy Idle Hub concluído\n\n'
                        printf -- '- **SHA publicado:** `%s`\n' "$IMAGE_TAG"
                        printf -- '- **Endpoint verificado:** `%s`\n' "$health_url"
                        printf -- '- **Resposta `/healthz`:** `%s`\n' "$response"
                    } >> "$GITHUB_STEP_SUMMARY"
                fi
                return 0
            fi
        fi
        printf 'Tentativa %d/%d para %s falhou; aguardando 3s...\n' "$attempt" "$max_attempts" "$health_url" >&2
        sleep 3
        (( attempt += 1 ))
    done

    fail "Validação pública HTTPS de ${health_url} com git_sha=${IMAGE_TAG} falhou após ${max_attempts} tentativas"
}

[[ "$#" -eq 1 && "$1" =~ ^(build|publish|verify-https)$ ]] || fail "Uso: scripts/deploy.sh {build|publish|verify-https}"
validate_sha "${IMAGE_TAG:-}" "IMAGE_TAG"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

case "$1" in
    build) build_release ;;
    publish) publish_release ;;
    verify-https) verify_https_release ;;
esac
