#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
APP_MANIFEST="${REPO_ROOT}/app/Cargo.toml"
INFO_PLIST_SRC="${REPO_ROOT}/app/Info.plist"
ENTITLEMENTS_PLIST="${REPO_ROOT}/app/entitlements.plist"
APP_NAME="Idle Hub"
BIN_NAME="idle-hub"

UNSIGNED_LOCAL="false"
REQUIRE_SIGNED="false"
REQUIRE_NOTARIZED="false"
SKIP_NOTARIZE="false"
SKIP_BUILD="false"
BINARY_PATH=""
VERSION=""
BUILD_NUMBER="${GITHUB_RUN_NUMBER:-1}"
DEFAULT_HUB_URL=""
GIT_SHA="${GITHUB_SHA:-}"
OUTPUT_DIR="${REPO_ROOT}/dist"

TMP_DIR=""
TEMP_API_KEY_FILE=""

fail() {
    printf '::error::%s\n' "$1" >&2
    exit 1
}

info() {
    printf '[package-dmg] %s\n' "$1"
}

warn() {
    printf '::warning::%s\n' "$1" >&2
}

cleanup() {
    if [[ -n "${TEMP_API_KEY_FILE}" && -f "${TEMP_API_KEY_FILE}" ]]; then
        rm -f "${TEMP_API_KEY_FILE}"
    fi
    if [[ -n "${TMP_DIR}" && -d "${TMP_DIR}" ]]; then
        rm -rf "${TMP_DIR}"
    fi
}
trap cleanup EXIT

usage() {
    cat <<'EOF'
Uso: scripts/package-dmg.sh [OPÇÕES]

Empacota o Idle Hub para macOS Apple Silicon (arm64) em um bundle `Idle Hub.app`
e uma imagem `.dmg` com checksum `.sha256`.

Opções:
  --unsigned-local          Modo local sem certificado Developer ID nem notarização
                            (usa assinatura ad-hoc com Hardened Runtime e app/entitlements.plist).
  --require-signed          Falha se APPLE_SIGNING_IDENTITY não estiver configurado.
  --require-notarized       Falha se credenciais do Apple Notary não estiverem configuradas.
  --skip-notarize           Pula a submissão ao Apple Notary (incompatível com --require-notarized).
  --skip-build              Reaproveita binário já compilado em vez de executar cargo build.
  --binary <caminho>        Caminho explícito do binário arm64 idle-hub (implica --skip-build).
  --version <semver>        Versão (CFBundleShortVersionString e nome do .dmg; padrão: app/Cargo.toml).
  --build-number <numero>   Número de build (CFBundleVersion; padrão: GITHUB_RUN_NUMBER ou 1).
  --default-hub-url <url>   URL padrão do servidor embutida em tempo de compilação (IDLE_HUB_DEFAULT_URL).
  --git-sha <sha>           SHA Git embutido em tempo de compilação (IDLE_HUB_GIT_SHA).
  --output-dir <dir>        Diretório de saída dos artefatos (padrão: dist/).
  -h, --help                Exibe esta ajuda.

Variáveis de ambiente suportadas (modo assinado / notarizado):
  APPLE_SIGNING_IDENTITY        Identidade Developer ID Application (ex.: "Developer ID Application: ... (TEAMID)")
  APPLE_KEYCHAIN_PATH           Keychain específico para codesign (opcional; usado em CI)
  NOTARYTOOL_KEYCHAIN_PROFILE   Perfil salvo no notarytool (opção 1 de notarização)
  NOTARYTOOL_KEYCHAIN_PATH      Keychain do perfil notarytool (opcional)
  APPLE_API_KEY_ID              Key ID da App Store Connect API (opção 2 — recomendada em CI)
  APPLE_API_ISSUER_ID           Issuer ID da App Store Connect API
  APPLE_API_KEY_PATH            Caminho para arquivo AuthKey_<ID>.p8
  APPLE_API_KEY_P8_BASE64       Conteúdo do arquivo .p8 em base64 (alternativa a APPLE_API_KEY_PATH)
  APPLE_ID                      Apple ID para notarização (opção 3)
  APPLE_TEAM_ID                 Team ID da conta Apple Developer
  APPLE_APP_SPECIFIC_PASSWORD   Senha específica de app do Apple ID
EOF
}

read_cargo_version() {
    local ver
    ver="$(sed -nE 's/^version = "([^"]+)"/\1/p' "${APP_MANIFEST}" | head -n 1)"
    [[ -n "${ver}" ]] || fail "Não foi possível ler a versão em ${APP_MANIFEST}"
    printf '%s' "${ver}"
}

parse_args() {
    while [[ "$#" -gt 0 ]]; do
        case "$1" in
            --unsigned-local)
                UNSIGNED_LOCAL="true"
                shift
                ;;
            --require-signed)
                REQUIRE_SIGNED="true"
                shift
                ;;
            --require-notarized)
                REQUIRE_NOTARIZED="true"
                shift
                ;;
            --skip-notarize)
                SKIP_NOTARIZE="true"
                shift
                ;;
            --skip-build)
                SKIP_BUILD="true"
                shift
                ;;
            --binary)
                [[ "$#" -ge 2 ]] || fail "A opção --binary exige um caminho"
                BINARY_PATH="$2"
                SKIP_BUILD="true"
                shift 2
                ;;
            --version)
                [[ "$#" -ge 2 ]] || fail "A opção --version exige um valor"
                VERSION="$2"
                shift 2
                ;;
            --build-number)
                [[ "$#" -ge 2 ]] || fail "A opção --build-number exige um valor"
                BUILD_NUMBER="$2"
                shift 2
                ;;
            --default-hub-url)
                [[ "$#" -ge 2 ]] || fail "A opção --default-hub-url exige uma URL"
                DEFAULT_HUB_URL="$2"
                shift 2
                ;;
            --git-sha)
                [[ "$#" -ge 2 ]] || fail "A opção --git-sha exige um valor"
                GIT_SHA="$2"
                shift 2
                ;;
            --output-dir)
                [[ "$#" -ge 2 ]] || fail "A opção --output-dir exige um diretório"
                OUTPUT_DIR="$2"
                shift 2
                ;;
            -h|--help)
                usage
                exit 0
                ;;
            *)
                fail "Opção desconhecida: $1 (use --help para ver as opções)"
                ;;
        esac
    done
}

validate_inputs() {
    [[ "$(uname -s)" == "Darwin" ]] || fail "Este script precisa ser executado no macOS (Darwin)."

    for cmd in codesign hdiutil plutil lipo ditto shasum xattr; do
        command -v "${cmd}" >/dev/null 2>&1 || fail "Ferramenta obrigatória do macOS ausente: ${cmd}"
    done
    [[ -x "/usr/libexec/PlistBuddy" ]] || fail "Ferramenta obrigatória ausente: /usr/libexec/PlistBuddy"

    [[ -f "${INFO_PLIST_SRC}" ]] || fail "Info.plist não encontrado em ${INFO_PLIST_SRC}"
    [[ -f "${ENTITLEMENTS_PLIST}" ]] || fail "entitlements.plist não encontrado em ${ENTITLEMENTS_PLIST}"

    plutil -lint "${INFO_PLIST_SRC}" >/dev/null || fail "app/Info.plist inválido"
    plutil -lint "${ENTITLEMENTS_PLIST}" >/dev/null || fail "app/entitlements.plist inválido"

    if [[ -z "${VERSION}" ]]; then
        VERSION="$(read_cargo_version)"
    fi
    [[ "${VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]] \
        || fail "Versão inválida '${VERSION}' (use semver, ex.: 0.1.0)"
    [[ "${BUILD_NUMBER}" =~ ^[0-9]+(\.[0-9]+)*$ ]] \
        || fail "Número de build inválido '${BUILD_NUMBER}' (use apenas dígitos separados por ponto)"

    if [[ -n "${DEFAULT_HUB_URL}" ]]; then
        DEFAULT_HUB_URL="${DEFAULT_HUB_URL%/}"
        if [[ "${REQUIRE_SIGNED}" == "true" ]]; then
            [[ "${DEFAULT_HUB_URL}" =~ ^https://[a-zA-Z0-9._:-]+(/[a-zA-Z0-9._/-]*)?$ ]] \
                || fail "Em build de release assinado, --default-hub-url precisa usar https:// (recebido: '${DEFAULT_HUB_URL}')"
        else
            [[ "${DEFAULT_HUB_URL}" =~ ^https://[a-zA-Z0-9._:-]+(/[a-zA-Z0-9._/-]*)?$ || "${DEFAULT_HUB_URL}" =~ ^http://(127\.0\.0\.1|localhost|\[::1\])(:[0-9]+)?(/[a-zA-Z0-9._/-]*)?$ ]] \
                || fail "--default-hub-url inválido '${DEFAULT_HUB_URL}'"
        fi
    fi

    if [[ "${UNSIGNED_LOCAL}" == "true" ]]; then
        if [[ "${REQUIRE_SIGNED}" == "true" || "${REQUIRE_NOTARIZED}" == "true" ]]; then
            fail "--unsigned-local não pode ser combinado com --require-signed ou --require-notarized"
        fi
    else
        if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
            fail "APPLE_SIGNING_IDENTITY não configurado. Defina uma identidade Developer ID Application ou passe --unsigned-local explicitamente para validação local."
        fi
    fi

    if [[ "${REQUIRE_NOTARIZED}" == "true" && "${SKIP_NOTARIZE}" == "true" ]]; then
        fail "--require-notarized não pode ser combinado com --skip-notarize"
    fi

    if [[ -z "${GIT_SHA}" ]]; then
        if command -v git >/dev/null 2>&1; then
            GIT_SHA="$(git -C "${REPO_ROOT}" rev-parse HEAD 2>/dev/null || true)"
        fi
        if [[ -z "${GIT_SHA}" ]]; then
            GIT_SHA="unknown"
        fi
    fi
}

NOTARY_ARGS=()
NOTARY_MODE="none"

detect_notary_auth() {
    NOTARY_ARGS=()
    NOTARY_MODE="none"

    if [[ "${UNSIGNED_LOCAL}" == "true" || "${SKIP_NOTARIZE}" == "true" ]]; then
        return 0
    fi

    if [[ -n "${NOTARYTOOL_KEYCHAIN_PROFILE:-}" ]]; then
        NOTARY_MODE="keychain_profile"
        NOTARY_ARGS=(--keychain-profile "${NOTARYTOOL_KEYCHAIN_PROFILE}")
        if [[ -n "${NOTARYTOOL_KEYCHAIN_PATH:-}" ]]; then
            NOTARY_ARGS+=(--keychain "${NOTARYTOOL_KEYCHAIN_PATH}")
        fi
        return 0
    fi

    if [[ -n "${APPLE_API_KEY_ID:-}" && -n "${APPLE_API_ISSUER_ID:-}" ]] \
        && [[ -n "${APPLE_API_KEY_PATH:-}" || -n "${APPLE_API_KEY_P8_BASE64:-}" ]]; then
        NOTARY_MODE="asc_api_key"
        local key_file="${APPLE_API_KEY_PATH:-}"
        if [[ -z "${key_file}" ]]; then
            TEMP_API_KEY_FILE="$(mktemp "${TMP_DIR}/AuthKey_XXXXXX.p8")"
            chmod 600 "${TEMP_API_KEY_FILE}"
            printf '%s' "${APPLE_API_KEY_P8_BASE64}" | tr -d '\r\n' | base64 --decode > "${TEMP_API_KEY_FILE}"
            key_file="${TEMP_API_KEY_FILE}"
        fi
        [[ -f "${key_file}" ]] || fail "Arquivo de chave App Store Connect (.p8) não encontrado: ${key_file}"
        NOTARY_ARGS=(
            --key "${key_file}"
            --key-id "${APPLE_API_KEY_ID}"
            --issuer "${APPLE_API_ISSUER_ID}"
        )
        return 0
    fi

    if [[ -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_SPECIFIC_PASSWORD:-}" ]]; then
        NOTARY_MODE="apple_id"
        NOTARY_ARGS=(
            --apple-id "${APPLE_ID}"
            --team-id "${APPLE_TEAM_ID}"
            --password "${APPLE_APP_SPECIFIC_PASSWORD}"
        )
        return 0
    fi

    if [[ "${REQUIRE_NOTARIZED}" == "true" ]]; then
        fail "Credenciais do Apple Notary ausentes. Configure NOTARYTOOL_KEYCHAIN_PROFILE, ou APPLE_API_KEY_ID + APPLE_API_ISSUER_ID + (APPLE_API_KEY_PATH|APPLE_API_KEY_P8_BASE64), ou APPLE_ID + APPLE_TEAM_ID + APPLE_APP_SPECIFIC_PASSWORD."
    fi

    warn "Nenhuma credencial do Apple Notary configurada; o .dmg será assinado, mas NÃO notarizado."
}

build_binary() {
    if [[ "${SKIP_BUILD}" == "true" ]]; then
        if [[ -z "${BINARY_PATH}" ]]; then
            if [[ -x "${REPO_ROOT}/app/target/aarch64-apple-darwin/release/${BIN_NAME}" ]]; then
                BINARY_PATH="${REPO_ROOT}/app/target/aarch64-apple-darwin/release/${BIN_NAME}"
            elif [[ -x "${REPO_ROOT}/app/target/release/${BIN_NAME}" ]]; then
                BINARY_PATH="${REPO_ROOT}/app/target/release/${BIN_NAME}"
            else
                fail "--skip-build foi informado, mas nenhum binário release foi encontrado em app/target/"
            fi
        fi
        [[ -x "${BINARY_PATH}" ]] || fail "Binário não encontrado ou sem permissão de execução: ${BINARY_PATH}"
        info "Reaproveitando binário existente: ${BINARY_PATH}"
        return 0
    fi

    command -v cargo >/dev/null 2>&1 || fail "cargo não encontrado no PATH"

    local host_arch
    host_arch="$(uname -m)"
    local -a cargo_args=(build --manifest-path "${APP_MANIFEST}" --release --locked)
    if [[ "${host_arch}" == "arm64" ]]; then
        BINARY_PATH="${REPO_ROOT}/app/target/release/${BIN_NAME}"
    else
        cargo_args+=(--target aarch64-apple-darwin)
        BINARY_PATH="${REPO_ROOT}/app/target/aarch64-apple-darwin/release/${BIN_NAME}"
    fi

    info "Compilando ${BIN_NAME} (release, arm64, sha=${GIT_SHA}, default_hub_url=${DEFAULT_HUB_URL:-<padrão local>})..."
    local -a env_args=("IDLE_HUB_GIT_SHA=${GIT_SHA}")
    if [[ -n "${DEFAULT_HUB_URL}" ]]; then
        env_args+=("IDLE_HUB_DEFAULT_URL=${DEFAULT_HUB_URL}")
    fi

    env "${env_args[@]}" cargo "${cargo_args[@]}"
    [[ -x "${BINARY_PATH}" ]] || fail "Binário esperado não foi gerado em ${BINARY_PATH}"
}

verify_arm64_binary() {
    local archs
    archs="$(lipo -archs "${BINARY_PATH}" 2>/dev/null || true)"
    [[ "${archs}" == "arm64" ]] \
        || fail "Arquitetura inválida para ${BINARY_PATH}: '${archs}' (esperado exclusivamente 'arm64' Apple Silicon)"
    info "Binário Apple Silicon verificado (${archs}): ${BINARY_PATH}"
}

assemble_app_bundle() {
    local app_path="$1"
    rm -rf "${app_path}"
    mkdir -p "${app_path}/Contents/MacOS" "${app_path}/Contents/Resources"

    cp "${BINARY_PATH}" "${app_path}/Contents/MacOS/${BIN_NAME}"
    chmod 0755 "${app_path}/Contents/MacOS/${BIN_NAME}"

    cp "${INFO_PLIST_SRC}" "${app_path}/Contents/Info.plist"
    /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString ${VERSION}" "${app_path}/Contents/Info.plist"
    /usr/libexec/PlistBuddy -c "Set :CFBundleVersion ${BUILD_NUMBER}" "${app_path}/Contents/Info.plist"
    plutil -lint "${app_path}/Contents/Info.plist" >/dev/null

    printf 'APPL????' > "${app_path}/Contents/PkgInfo"

    if [[ -d "${REPO_ROOT}/app/Resources" ]]; then
        cp -R "${REPO_ROOT}/app/Resources/." "${app_path}/Contents/Resources/"
    fi

    # Remove atributos estendidos/detritus do Finder antes da assinatura.
    xattr -cr "${app_path}"
    info "Bundle montado: ${app_path}"
}

sign_app_bundle() {
    local app_path="$1"
    local -a sign_args=(--force --options runtime --entitlements "${ENTITLEMENTS_PLIST}")

    if [[ "${UNSIGNED_LOCAL}" == "true" ]]; then
        warn "Modo --unsigned-local: assinando ${APP_NAME}.app apenas com assinatura ad-hoc (não distribuir publicamente)."
        codesign "${sign_args[@]}" --sign - "${app_path}"
    else
        sign_args+=(--timestamp --sign "${APPLE_SIGNING_IDENTITY}")
        if [[ -n "${APPLE_KEYCHAIN_PATH:-}" ]]; then
            sign_args+=(--keychain "${APPLE_KEYCHAIN_PATH}")
        fi
        info "Assinando ${APP_NAME}.app com Developer ID e Hardened Runtime..."
        codesign "${sign_args[@]}" "${app_path}"
    fi

    codesign --verify --deep --strict --verbose=2 "${app_path}"
    local entitlements_xml
    entitlements_xml="$(codesign -d --entitlements - --xml "${app_path}" 2>/dev/null || true)"
    [[ "${entitlements_xml}" == *"com.apple.security.cs.allow-jit"* ]] \
        || fail "Entitlements de Hardened Runtime não encontrados na assinatura de ${app_path}"
    info "Assinatura e entitlements verificados em ${app_path}"
}

submit_to_notary() {
    local target_path="$1"
    local label="$2"
    local result_json="${TMP_DIR}/notary-${label}.json"

    info "Submetendo ${label} para Apple Notary (${NOTARY_MODE})..."
    if ! xcrun notarytool submit "${target_path}" "${NOTARY_ARGS[@]}" --wait --output-format json > "${result_json}"; then
        cat "${result_json}" >&2 || true
        fail "xcrun notarytool submit falhou para ${label}"
    fi

    local status submission_id
    status="$(python3 -c 'import json, sys; d = json.load(open(sys.argv[1])); print(d.get("status", ""))' "${result_json}")"
    submission_id="$(python3 -c 'import json, sys; d = json.load(open(sys.argv[1])); print(d.get("id", ""))' "${result_json}")"
    info "Apple Notary (${label}): id=${submission_id:-desconhecido} status=${status:-desconhecido}"

    if [[ "${status}" != "Accepted" ]]; then
        if [[ -n "${submission_id}" ]]; then
            xcrun notarytool log "${submission_id}" "${NOTARY_ARGS[@]}" >&2 || true
        fi
        fail "Notarização da Apple rejeitada para ${label} (status: ${status})"
    fi
}

notarize_app_bundle() {
    local app_path="$1"
    if [[ "${NOTARY_MODE}" == "none" ]]; then
        return 0
    fi

    local app_zip="${TMP_DIR}/Idle-Hub-app.zip"
    ditto -c -k --keepParent "${app_path}" "${app_zip}"
    submit_to_notary "${app_zip}" "app-bundle"

    xcrun stapler staple "${app_path}"
    xcrun stapler validate "${app_path}"
    spctl --assess --type execute --verbose=4 "${app_path}"
    info "Ticket de notarização grampeado e Gatekeeper (spctl) aprovado para ${app_path}"
}

create_dmg_image() {
    local app_path="$1"
    local dmg_path="$2"
    local staging_dir="${TMP_DIR}/dmg-staging"

    rm -rf "${staging_dir}" "${dmg_path}"
    mkdir -p "${staging_dir}"

    ditto "${app_path}" "${staging_dir}/${APP_NAME}.app"
    ln -s /Applications "${staging_dir}/Applications"

    local attempt=1
    local max_attempts=3
    while (( attempt <= max_attempts )); do
        info "Gerando imagem DMG compactada (UDZO) — tentativa ${attempt}/${max_attempts}..."
        if hdiutil create \
            -volname "${APP_NAME} ${VERSION}" \
            -srcfolder "${staging_dir}" \
            -ov \
            -format UDZO \
            -imagekey zlib-level=9 \
            "${dmg_path}"; then
            break
        fi
        if (( attempt == max_attempts )); then
            fail "hdiutil create falhou após ${max_attempts} tentativas"
        fi
        sleep 3
        (( attempt += 1 ))
    done

    hdiutil verify "${dmg_path}"
    info "Imagem DMG criada e verificada: ${dmg_path}"
}

sign_and_notarize_dmg() {
    local dmg_path="$1"

    if [[ "${UNSIGNED_LOCAL}" == "true" ]]; then
        return 0
    fi

    local -a sign_args=(--force --timestamp --sign "${APPLE_SIGNING_IDENTITY}")
    if [[ -n "${APPLE_KEYCHAIN_PATH:-}" ]]; then
        sign_args+=(--keychain "${APPLE_KEYCHAIN_PATH}")
    fi

    info "Assinando imagem .dmg com Developer ID..."
    codesign "${sign_args[@]}" "${dmg_path}"
    codesign --verify --verbose=2 "${dmg_path}"

    if [[ "${NOTARY_MODE}" != "none" ]]; then
        submit_to_notary "${dmg_path}" "dmg-image"
        xcrun stapler staple "${dmg_path}"
        xcrun stapler validate "${dmg_path}"
        spctl --assess --type open --context context:primary-signature --verbose=4 "${dmg_path}"
        info "Ticket de notarização grampeado e Gatekeeper (spctl) aprovado para ${dmg_path}"
    fi
}

generate_checksum() {
    local dmg_path="$1"
    local sha_path="${dmg_path}.sha256"
    local dmg_dir dmg_file sha_file
    dmg_dir="$(dirname "${dmg_path}")"
    dmg_file="$(basename "${dmg_path}")"
    sha_file="$(basename "${sha_path}")"

    (
        cd "${dmg_dir}"
        shasum -a 256 "${dmg_file}" > "${sha_file}"
        shasum -a 256 -c "${sha_file}"
    )
}

main() {
    parse_args "$@"
    validate_inputs

    mkdir -p "${OUTPUT_DIR}"
    OUTPUT_DIR="$(cd "${OUTPUT_DIR}" && pwd)"
    TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/idle-hub-package-XXXXXX")"

    detect_notary_auth
    build_binary
    verify_arm64_binary

    local app_path="${OUTPUT_DIR}/${APP_NAME}.app"
    local dmg_path="${OUTPUT_DIR}/Idle-Hub-${VERSION}-macos-arm64.dmg"
    local sha_path="${dmg_path}.sha256"

    assemble_app_bundle "${app_path}"
    sign_app_bundle "${app_path}"
    notarize_app_bundle "${app_path}"
    create_dmg_image "${app_path}" "${dmg_path}"
    sign_and_notarize_dmg "${dmg_path}"
    generate_checksum "${dmg_path}"

    local signing_summary="developer-id"
    if [[ "${UNSIGNED_LOCAL}" == "true" ]]; then
        signing_summary="ad-hoc-local (NÃO apto para distribuição pública)"
    fi

    printf '\n=== Empacotamento concluído ===\n'
    printf 'Versão:        %s (build %s)\n' "${VERSION}" "${BUILD_NUMBER}"
    printf 'Arquitetura:   arm64 (Apple Silicon)\n'
    printf 'Assinatura:    %s\n' "${signing_summary}"
    printf 'Notarização:   %s\n' "${NOTARY_MODE}"
    printf 'App Bundle:    %s\n' "${app_path}"
    printf 'DMG:           %s\n' "${dmg_path}"
    printf 'SHA-256:       %s\n' "$(cat "${sha_path}")"
}

main "$@"
