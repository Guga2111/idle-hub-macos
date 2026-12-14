# Validação #261 — Abas, agrupamento por jogo e perfis isolados persistentes

**Data:** 13/12/2026  
**Tarefa Oriens:** #261 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `ba08ee6` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Validação #260 — Isolamento, execução em segundo plano e orçamento do WebKit](./2026-12-13-webkit-isolamento-segundo-plano.md)

---

## 1. Resumo da entrega

O aplicativo nativo em `app/` (**Rust + AppKit + WebKit + SQLite**, binário `idle-hub`, `CFBundleIdentifier = com.idlehub.macos`) foi evoluído para entregar o fluxo de abas, agrupamento por jogo na sidebar, validação estrita de URLs HTTPS, persistência local em SQLite, limite independente de até 4 sessões simultâneas por jogo e perfis WebKit isolados e restauráveis entre execuções:

- **`app/src/url_policy.rs`:** validação estrita de URLs HTTPS (`url::Url`), rejeitando `http://`, ausência de esquema, protocolos não suportados (`file://`, `javascript://`, `ftp://`, etc.), credenciais embutidas na URL e caracteres de controle com mensagens de orientação em PT-BR; derivação determinística da chave de agrupamento por origem canônica (`host[:port]`, normalizando maiúsculas e prefixo `www.`).
- **`app/src/model.rs` e `app/src/storage.rs`:** persistência transacional em SQLite (`~/Library/Application Support/IdleHub/idle-hub.sqlite3`) com `PRAGMA foreign_keys = ON` e `journal_mode = WAL`, armazenando somente metadados do hub (`game_groups`, `account_profiles`, `app_state`) — **sem armazenar cookies, saves ou dados de jogos fora do WebKit**. O limite de 4 sessões ativas por grupo de jogo é garantido atomicamente em transação SQLite.
- **`app/src/hub.rs`:** gerenciador de domínio puro (independente de AppKit) controlando abertura de abas, agrupamento por jogo, geração/preservação de UUIDs de perfil (`WKWebsiteDataStore`), alternância de conta, encerramento de sessão mantendo perfil salvo inativo, reativação respeitando o limite 4/4, remoção permanente de perfil e restauração completa na reabertura do app.
- **`app/src/macos_app.rs`:** interface nativa AppKit + WebKit com:
  - Sidebar esquerda agrupada por jogo (nome do jogo, origem, contador `N/4`, botão `+` global e por grupo, identificação de cada conta ativa ou encerrada, encerramento `×`, reabertura `▶` e remoção `⌫`).
  - Painel nativo **Nova aba** acionado pelo botão `+` (ou `⌘T`) com campos para URL HTTPS, nome do jogo (opcional) e nome da conta (opcional), mais banner inline de erro/orientação para URLs inválidas ou limite 4/4 atingido.
  - Área principal exibindo **somente o jogo selecionado** (`WKWebView` ocupando 100% da área principal após abertura).
  - Garantias obrigatórias da #260 mantidas integralmente: `CFBundleIdentifier` fixo (`com.idlehub.macos`) embutido em `__TEXT,__info_plist`, `WKWebsiteDataStore(forIdentifier:)` por UUID persistente, `WKInactiveSchedulingPolicy::None` por padrão, asserção `NSProcessInfo` (`UserInitiatedAllowingIdleSystemSleep`) ativa **somente enquanto há ≥ 1 sessão ativa** (liberada ao voltar para 0 sessões) e `setHidden(true)` em todas as `WKWebView`s não visíveis (abas em segundo plano, enquanto o painel `+` está aberto e ao ocultar a janela).
- **`app/scripts/validate_tabs_profiles.py`:** suíte reproduzível que executa o binário real `idle-hub` e comprova ponta a ponta todos os 3 critérios de aceite da #261.

---

## 2. Verificações de formatação, lint, testes unitários e build

Executadas a partir de `app/` no worktree da tarefa:

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cd app
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
cargo build --release
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `cargo fmt --check` | Passou (exit 0) | Formatação limpa em todos os arquivos Rust |
| `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `cargo test` | Passou (exit 0) | `17 passed; 0 failed` (`url_policy`, `storage`, `hub`, `config`, `control`) |
| `cargo build` | Passou (exit 0) | Compilação `dev` limpa com `Info.plist` (`com.idlehub.macos`) embutido |
| `cargo build --release` | Passou (exit 0) | Binário `app/target/release/idle-hub` validado na suíte ponta a ponta |

### Cobertura dos testes automatizados (`cargo test`)

- **Validação de URL HTTPS (`url_policy::tests`, `hub::tests`):** aceita e normaliza URLs HTTPS (incluindo portas não padrão, maiúsculas e `www.`); rejeita entrada vazia, URL sem esquema, `http://`, `file://`, `javascript:`, `ftp://`, credenciais embutidas (`https://user:pass@...`), host ausente e caracteres de controle, sempre com mensagem clara em PT-BR e sem mutar o estado.
- **Persistência em SQLite (`storage::tests`, `hub::tests`):** verifica criação apenas das tabelas de metadados (`account_profiles`, `app_state`, `game_groups`), persistência e restauração completa após fechar/reabrir o arquivo `.sqlite3`, remoção automática de grupos vazios e preservação da conta selecionada.
- **Agrupamento por jogo (`url_policy::tests`, `hub::tests`):** URLs da mesma origem (mesmo com `www.` ou caminhos/queries diferentes) compartilham o mesmo grupo de jogo; origens ou portas distintas criam grupos separados.
- **Geração e restauração de UUIDs de perfil (`hub::tests`):** contas do mesmo jogo recebem UUIDs v4 distintos; encerrar e reabrir uma conta ou reiniciar o app preserva exatamente o mesmo `data_store_uuid`.
- **Bloqueio da 5ª sessão simultânea no mesmo jogo (`hub::tests`):** bloqueia a abertura de uma 5ª sessão nova com `HubError::GameSessionLimitReached` e orientação explícita; após encerrar 1 sessão, permite abrir a 5ª; enquanto 4 sessões estiverem ativas, também bloqueia reativar a conta encerrada salva.
- **Independência do limite entre jogos distintos (`hub::tests`):** 4/4 sessões ativas no Jogo A não impedem abrir 4/4 sessões no Jogo B; encerrar uma sessão no Jogo B não libera vaga no Jogo A.

---

## 3. Validação em execução real do app (suíte reproduzível)

**Comando executado:**

```sh
python3 app/scripts/validate_tabs_profiles.py \
  --bin app/target/release/idle-hub \
  --out /tmp/validation_261.json
```

**Ambiente:** Apple Silicon (`arm64`), macOS 26.6, binário `app/target/release/idle-hub` com `CFBundleIdentifier = com.idlehub.macos` embutido em `__TEXT,__info_plist`, usando um `--state-dir` temporário limpo e dois jogos HTTPS reais distintos (**Evolve Idle** em `https://pmotschmann.github.io/Evolve/` e **Trimps** em `https://trimps.github.io/`).

### 3.1 Comprovação dos 3 critérios de aceite (Oriens #261)

#### Critério 1 — Abertura via botão `+` com URL HTTPS, área principal exclusiva do jogo e sidebar agrupada

- Na inicialização sem perfis salvos, o app abriu diretamente o painel nativo **Nova aba** (`main_view_mode = "new_tab"`), com `0` `WKWebView`s e asserção `NSProcessInfo` inativa (`activity_assertion_active = false`).
- Quatro URLs inválidas submetidas pelos campos nativos `NSTextField` foram rejeitadas com mensagem exibida no banner inline do painel e zero `WKWebView`s criadas:
  - `http://pmotschmann.github.io/Evolve/` → *"URLs HTTP não são permitidas por segurança. Informe um endereço com https://."*
  - `file:///etc/passwd` → *"O protocolo "file://" não é suportado. Informe uma URL web segura começando com https://."*
  - `pmotschmann.github.io/Evolve/` → *"A URL precisa começar com https:// (ex.: https://jogo.exemplo.com)."*
  - `https://user:secret@example.com/game` → *"Não inclua usuário ou senha na URL. Faça login diretamente dentro da aba do jogo."*
- Após informar `https://pmotschmann.github.io/Evolve/` com nome do jogo `"Evolve Idle"` e conta `"Evolve 1"`, a área principal exibiu **somente** a `WKWebView` do jogo selecionado (`main_view_mode = "game"`, `visible_webview_account_ids = [<id-da-conta-selecionada>]`), a sidebar exibiu o grupo `Evolve Idle` (`pmotschmann.github.io`, `1/4`) com a conta `Evolve 1`, e a asserção anti-App-Nap passou a ficar ativa (`activity_assertion_active = true`).

#### Critério 2 — 4 sessões independentes do mesmo jogo e bloqueio da 5ª sessão simultânea

- Foram abertas 4 contas simultâneas para `https://pmotschmann.github.io/Evolve/` (`Evolve 1` a `Evolve 4`), todas agrupadas sob um único grupo `Evolve Idle` (`4/4`), com **4 UUIDs distintos**, **4 processos `com.apple.WebKit.WebContent` distintos** e **4 diretórios persistidos em `~/Library/WebKit/com.idlehub.macos/WebsiteDataStore/<UUID>`**.
- Cada sessão gravou cookie próprio (`idle_hub_e2e`), `localStorage` próprio, registro em `IndexedDB` (`idle_hub_261_db`) e interagiu de forma distinta no jogo gerando saves independentes em `localStorage['evolved']`. Ao alternar entre todas as 4 contas, apenas a `WKWebView` selecionada ficou visível (`setHidden(false)`) e as outras 3 permaneceram ocultas (`setHidden(true)`), com zero mistura de dados.
- Tentar abrir a **5ª sessão simultânea** no mesmo jogo (tanto na URL idêntica quanto na variante `https://www.pmotschmann.github.io/Evolve/?tab=extra` com nome de jogo diferente) foi **bloqueado** com orientação exibida inline na UI:
  > `Limite de 4 sessões simultâneas atingido para "Evolve Idle" (4/4 ativas). Encerre uma sessão deste jogo antes de abrir outra.`
- Ao encerrar `Evolve 4`, o perfil permaneceu salvo como inativo na sidebar (`3/4` ativas), permitindo abrir `Evolve 5` (`4/4`). Tentar reativar a conta salva `Evolve 4` com 4 sessões já ativas foi igualmente bloqueado com aviso na sidebar. Ao encerrar `Evolve 5`, reativar `Evolve 4` restaurou exatamente seu UUID original (`dc1e2f7e-369a-404b-9d52-c6c70ee3427d`) e seus dados isolados (`evolve-4`, save `5320` bytes).

#### Critério 3 — Limite independente entre jogos distintos e restauração após reabrir o app

- Com **Evolve Idle** cheio (`4/4`), abrir 4 contas simultâneas de **Trimps** (`https://trimps.github.io/`, `Trimps 1` a `Trimps 4`) funcionou normalmente (sidebar com 2 grupos: `Evolve Idle 4/4` e `Trimps 4/4`; 8 `WKWebView`s ativas, apenas 1 visível na área principal).
- A 5ª sessão simultânea em **Trimps** foi bloqueada de forma independente, e encerrar uma sessão em **Evolve Idle** não liberou vaga em **Trimps**.
- Inspeção direta do arquivo `idle-hub.sqlite3` confirmou apenas as tabelas `account_profiles`, `app_state` e `game_groups`, sem nenhum vazamento de cookies, tokens ou saves do jogo no SQLite.
- Ao ocultar a janela (`window = hidden`), todas as 8 `WKWebView`s receberam `setHidden(true)` (`visible_webview_account_ids = []`), preservando a diretriz de economia de energia da #260.
- Após encerrar completamente o processo do `idle-hub` e **reabrir o app** apontando para o mesmo `--state-dir` (Run 2, **zero gravações**), todos os grupos, contas ativas (4 do Evolve Idle + 4 do Trimps), conta salva inativa (`Evolve 5`), conta selecionada e estados isolados no WebKit foram restaurados integralmente:

| Conta restaurada | Grupo | `data_store_uuid` (`WKWebsiteDataStore`) | Cookie (`idle_hub_e2e`) | `localStorage` | `IndexedDB` | Save Evolve (`localStorage['evolved']`) |
| --- | --- | --- | --- | --- | --- | ---: |
| `Evolve 1` | `Evolve Idle` | `9965c795-0691-4071-8d6a-decc1b726714` | `evolve-1:tok-evolve-1-9965c795` | `evolve-1` | `evolve-1` | `5306` bytes |
| `Evolve 2` | `Evolve Idle` | `f8f74fba-2d6b-46fc-929f-56eab85d7720` | `evolve-2:tok-evolve-2-f8f74fba` | `evolve-2` | `evolve-2` | `5312` bytes |
| `Evolve 3` | `Evolve Idle` | `dabb35da-09cf-4183-9c33-e3d0b71e6cf6` | `evolve-3:tok-evolve-3-dabb35da` | `evolve-3` | `evolve-3` | `5294` bytes |
| `Evolve 4` | `Evolve Idle` | `dc1e2f7e-369a-404b-9d52-c6c70ee3427d` | `evolve-4:tok-evolve-4-dc1e2f7e` | `evolve-4` | `evolve-4` | `5320` bytes |
| `Trimps 1` | `Trimps` | UUID independente | — | `trimps-1` | — | — |

- Ao remover todos os perfis de teste ao final da suíte, os grupos vazios foram limpos do SQLite, o app voltou ao painel **Nova aba** e a asserção `NSProcessInfo` foi liberada (`activity_assertion_active = false`).
