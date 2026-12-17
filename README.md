# Idle Hub para macOS

Hub nativo gratuito para jogos idle de navegador em Macs com **Apple Silicon (`arm64`)** e **macOS 14 Sonoma ou superior**.

O Idle Hub reúne múltiplas contas independentes do mesmo jogo em perfis isolados do WebKit (`WKWebsiteDataStore`), mantém as sessões ativas em segundo plano na barra de menus enquanto o Mac estiver acordado, alterna entre visão em foco e visão em grade sem recarregar e avisa pelo macOS quando uma conta precisa de atenção.

---

## Requisitos mínimos

- **Hardware:** Mac com Apple Silicon (`arm64` — M1, M2, M3, M4 ou superior). Macs Intel (`x86_64`) não são suportados.
- **Sistema operacional:** macOS 14.0 (Sonoma) ou superior.
- **Conexão:** acesso à internet para ativação inicial do Mac e carregamento dos jogos HTTPS. Após a ativação, o app continua operando normalmente mesmo que o servidor do hub fique temporariamente indisponível.

---

## Instalação (`.dmg`)

1. Baixe o arquivo `Idle-Hub-<versão>-macos-arm64.dmg` e o checksum `Idle-Hub-<versão>-macos-arm64.dmg.sha256` na página de **GitHub Releases**.
2. *(Recomendado)* Valide a integridade do download no Terminal:
   ```sh
   shasum -a 256 -c Idle-Hub-<versão>-macos-arm64.dmg.sha256
   ```
3. Dê duplo clique no `.dmg` e arraste **`Idle Hub.app`** para a pasta **`Applications`**.
4. Abra o **Idle Hub** a partir da pasta `Aplicativos` ou pelo Spotlight. Como o `.dmg` é distribuído de forma open source sem certificado pago Developer ID / notarização da Apple, na primeira execução autorize em **Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim** (ou execute `xattr -cr "/Applications/Idle Hub.app"`).

Para atualizar de uma versão anterior, encerre o app (`⌘Q`) e substitua `Idle Hub.app` em `Applications`: contas, perfis, saves e o modo de visualização são preservados. Consulte o guia completo da release, os passos de atualização a partir da `v0.2.0` e a matriz de compatibilidade em [`docs/release/mvp-dmg.md`](docs/release/mvp-dmg.md).

---

## Ativação no primeiro uso

1. Ao abrir o Idle Hub pela primeira vez, informe o nome deste Mac (pré-preenchido) e clique em **Vincular este Mac**.
2. O aplicativo abre seu navegador padrão no serviço do hub para criar conta ou entrar com e-mail e senha.
   - O cadastro **não envia e-mail**: guarde o **código de recuperação de uso único** exibido na tela.
3. Após aprovar o vínculo no navegador, o navegador redireciona automaticamente para o Idle Hub e a credencial do dispositivo é gravada nas **Chaves do macOS (Keychain)**.
4. A partir daí, você pode gerenciar seus jogos normalmente — inclusive se o servidor do hub ficar fora do ar — e pode revogar dispositivos vinculados a qualquer momento em `/conta`.

---

## Principais recursos

- **Perfis isolados por conta (`WKWebsiteDataStore`):** até **4 sessões simultâneas por jogo**, com cookies, `localStorage` e `IndexedDB` separados e persistentes entre reinícios.
- **Foco e Grade sem recarregar, barra lateral em 3 estados e métricas por conta:** alterne entre foco (`⌘⌥1`) e grade de até 4 quadros (`⌘⌥2` / `⌘G`), alterne a barra lateral entre expandida, compacta (`⌥⌘S`) e oculta (`⌃⌘S`). Cada conta ativa mostra o tempo de sessão e a memória física (RAM) que usa, e o rodapé **Memória do Idle Hub** traz o total do app. Interface nos temas claro e escuro, com um só conjunto de cores, espaçamentos e tipos.
- **Barra de menus e economia de energia:** fechar a janela (`⌘W`) ou minimizar (`⌘M`) mantém as sessões rodando em segundo plano enquanto oculta a renderização de tela para reduzir CPU e energia. **Sair (`⌘Q`)** encerra todas as sessões de forma limpa.
- **Reconexão automática, histórico e notificações:** recupera quedas de rede e travamentos de `WebContent` com backoff espaçado no mesmo perfil, grava histórico local em SQLite (`⌘Y`), reavalia sessões ao acordar da suspensão e notifica pelo macOS (`UNUserNotificationCenter`) quando tentativas se esgotam ou é preciso fazer login novamente.
- **Catálogo de jogos (`⌘K`) e TopIdle:** lista curada publicada pelo serviço do hub, com nome, categoria, URL oficial e compatibilidade testada. **Adicionar conta** abre a nova aba com a URL oficial e respeita o limite por jogo. A última versão fica no SQLite local e continua consultável sem conexão. Fichas com vínculo verificado (como **Foliary**) oferecem **Votar no TopIdle**, e o catálogo traz o **Ranking mensal do TopIdle**. Ambos abrem no painel lateral (abaixo); **⌘+clique** abre no navegador padrão.
- **Cofre local de logins (`⌘⇧L`):** salva credenciais de jogos apenas nas Chaves locais do macOS (fora do iCloud e fora do SQLite), exigindo Touch ID ou senha do Mac para revelar ou copiar, com limpeza da área de transferência após 60 s.
- **Painel lateral web (`⌘⌥L`):** cole o link de um canal da Twitch ou da Kick e clique em **Abrir canal** (ou Return) para ver a página oficial completa do canal, com chat, ao lado dos jogos, sem recarregar as sessões. **Assistir** carrega só o player. Nada toca antes de um desses cliques. O painel também exibe a votação e o ranking do TopIdle, só com o link oficial (HTTPS, `topidle.com`, apenas o identificador do jogo, sem dados da conta). Ele usa um perfil WebKit próprio e persistente, separado dos perfis de jogo, então o login no TopIdle (Discord ou Google), na Twitch ou na Kick fica salvo entre aberturas. O painel abre só o site carregado e os hosts do login dele: `discord.com` e `accounts.google.com` no TopIdle; `accounts.google.com` e `appleid.apple.com` na Kick (a Twitch faz o login no próprio `twitch.tv`). Outros links vão para o navegador padrão. **⌘+clique** em **Abrir canal** ou **Assistir**, e o botão **Abrir no navegador**, levam o canal (ou a página do TopIdle) ao navegador padrão, inclusive quando a página não carrega no painel ou o canal tem restrição de idade. **Esc** com o foco nos controles do painel fecha o painel. A divisória entre o jogo e o painel é arrastável (340–960 pt, padrão 920 pt, o jogo nunca abaixo de 360 pt), aceita `←`/`→` pelo teclado e a largura escolhida fica guardada; redimensionar não recarrega o jogo nem o painel.

---

## Compatibilidade de jogos

Você pode abrir **qualquer URL HTTPS** pelo botão **`+`** (`⌘T`). Resumo dos jogos validados no MVP:

| Jogo | URL | Status no catálogo | Observações |
| --- | --- | --- | --- |
| **Evolve Idle** | `https://pmotschmann.github.io/Evolve/` | Validado (4 contas simultâneas) | Web Worker ativo na barra de menus, saves independentes persistidos, ~9,3% de 1 núcleo CPU e ~603 MiB RAM com 4 sessões. |
| **Trimps** | `https://trimps.github.io/` | Validado (4 contas simultâneas) | Perfis isolados, grade 2×2 e restauração completa após reinício. |
| **Foliary** | `https://foliary.com.br/` | Não testado (vínculo TopIdle verificado) | Ficha verificada no TopIdle com botão **Votar no TopIdle** no catálogo; validação completa de 4 sessões pendente. |
| **Outros jogos HTTPS** | Qualquer `https://...` | Suportado | Jogos com anti-bot/CAPTCHA rigoroso ou dependentes exclusivamente de `requestAnimationFrame` podem exigir interação manual ou reduzir cadência em segundo plano. |

Detalhes completos em [`docs/release/mvp-dmg.md`](docs/release/mvp-dmg.md).

---

## Estrutura do repositório

| Diretório / Arquivo | Descrição |
| --- | --- |
| `app/` | Aplicativo nativo macOS em Rust (`AppKit` + `WebKit` + `SQLite` + `Keychain` + `UNUserNotificationCenter`), `Info.plist`, `entitlements.plist` e suítes E2E. |
| `server/` | Serviço web de autenticação, recuperação sem e-mail e vínculo de dispositivos em Rust (`Axum` + `PostgreSQL` + `SQLx`) e `Dockerfile`. |
| `deploy/` | `docker-compose.yml`, `.env.example` e modelo de proxy reverso Nginx para a VPS. |
| `scripts/` | Automação de deploy do servidor (`scripts/deploy.sh`) e empacotamento macOS `.app`/`.dmg` (`scripts/package-dmg.sh`). |
| `.github/workflows/` | CI unificado (`ci.yml`), deploy manual na VPS (`deploy.yml`) e build/assinatura/notarização/release do `.dmg` (`release-dmg.yml`). |
| `docs/` | Desenho do produto (`docs/plans/`), mockups e capturas de interface (`docs/design/`), notas de release (`docs/release/`), runbooks operacionais (`docs/runbooks/`) e relatórios de validação (`docs/validation/`). |

---

## Desenvolvimento e validação local

### Aplicativo macOS (`app/`)

```sh
cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

Para gerar e testar um `.dmg` localmente sem certificado Developer ID (apenas para verificação local):

```sh
./scripts/package-dmg.sh --unsigned-local
```

Para definir uma URL padrão de servidor em tempo de compilação:

```sh
IDLE_HUB_DEFAULT_URL="https://idlehub.seudominio.com" cargo build --manifest-path app/Cargo.toml --release --locked
```

### Servidor (`server/`)

```sh
cd server
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
TEST_DATABASE_URL="postgres://idlehub:senha@127.0.0.1:5432/idlehub" CI_REQUIRE_POSTGRES=1 cargo test --locked
cargo build --locked
```

---

## Runbooks operacionais

- [Notas de release e compatibilidade (`docs/release/mvp-dmg.md`)](docs/release/mvp-dmg.md)
- [Runbook de build, assinatura, notarização e publicação do `.dmg` (`docs/runbooks/release-dmg.md`)](docs/runbooks/release-dmg.md)
- [Runbook de deploy manual do servidor na VPS (`docs/runbooks/deploy-vps.md`)](docs/runbooks/deploy-vps.md)
- [Desenho da primeira versão (`docs/plans/2026-12-13-idle-hub-macos-design.md`)](docs/plans/2026-12-13-idle-hub-macos-design.md)
