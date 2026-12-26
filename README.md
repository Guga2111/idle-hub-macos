<div align="center">

# Idle Hub

**Todos os seus jogos idle de navegador, e todas as suas contas, em um só app nativo para macOS.**

[![CI](https://github.com/Guga2111/idle-hub-macos/actions/workflows/ci.yml/badge.svg)](https://github.com/Guga2111/idle-hub-macos/actions/workflows/ci.yml)
[![Última versão](https://img.shields.io/github/v/release/Guga2111/idle-hub-macos?label=vers%C3%A3o)](https://github.com/Guga2111/idle-hub-macos/releases/latest)
[![Licença MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-blue)](LICENSE)
![macOS 14+ · Apple Silicon](https://img.shields.io/badge/macOS-14%2B%20%C2%B7%20Apple%20Silicon-black)

[Baixar](https://github.com/Guga2111/idle-hub-macos/releases/latest) · [Recursos](#recursos) · [Compilar](#compilar-do-código) · [Contribuir](#contribuir)

<img src="docs/assets/grade.png" alt="Idle Hub em modo Grade com quatro sessões: Evolve Idle, Trimps e duas contas do pokeAFK" width="900">

</div>

*Idle Hub is a free, open source macOS app (Rust + AppKit + WebKit) that runs several accounts of browser idle games side by side, each in its own isolated profile. The interface is in Brazilian Portuguese.*

## Por que usar

- **Contas separadas de verdade:** cada conta tem o próprio perfil do WebKit, com cookies e saves isolados. São até 4 sessões por jogo.
- **Continua rodando:** feche a janela e as sessões seguem na barra de menus. Quedas e travamentos reconectam sozinhos.
- **Leve e nativo:** sem Electron. A memória de cada conta fica à vista.
- **Seus dados ficam no Mac:** histórico em SQLite local e logins nas Chaves do macOS.

## Recursos

> Os itens marcados com 🆕 já estão no código e entram na próxima versão publicada.

**Contas e janelas**

- Foco (`⌥⌘1`) e Grade de até 4 quadros (`⌥⌘2`), sem recarregar os jogos.
- 🆕 Conta em janela própria (`⇧⌘P`), zoom e som por conta e sincronização opcional de controles.
- Reconexão automática, histórico local (`⌘Y`) e avisos do macOS.
- Cofre de logins (`⇧⌘L`) nas Chaves do macOS, com Touch ID ou senha.
- Catálogo de jogos (`⌘K`).

**Lives e votação**

- Painel lateral (`⌥⌘L`) com a página da Twitch ou da Kick ao lado do jogo.
- Votação e ranking do TopIdle no mesmo painel. 🆕 Contagem e aviso de quando dá para votar de novo.

**🆕 Central pokeAFK** (`⇧⌘K`)

<img src="docs/assets/central-pokeafk.png" alt="Central pokeAFK com ranking de caçadas" width="900">

- Ranking de caçadas, calculadora, Farm XP, radar do mercado, bolsa e histórico de capturas.
- Fila de lives parceiras: quem está ao vivo, custo de cada bônus e modo leve (160p, volume em 1%).

**🆕 Monitor de caçadas** (`⌥⌘M`)

<img src="docs/assets/monitor.png" alt="Monitor de caçadas com o estado e as tarefas de três contas" width="360">

- Uma janela separada, para deixar em outra tela, que diz **o que fazer em cada conta**: entrar, voltar à caça, reviver, comprar itens ou votar.
- Soma saldo, XP, shinies e abates das contas. O jogo só atualiza esses números com o Analisador (`H`) aberto.
- *Imagem com dados de exemplo.*

O módulo do pokeAFK só **lê** o que o jogo já mostra na tela. Ele não joga, não compra e não resgata nada por você. A sincronização de controles é opcional e repete em outras contas o que você mesmo faz; confira as regras de cada jogo antes de usá-la.

## Instalação

Requer **macOS 14 (Sonoma) ou superior** em um Mac com **Apple Silicon**.

1. Baixe o `.dmg` na [última versão](https://github.com/Guga2111/idle-hub-macos/releases/latest).
2. Arraste **Idle Hub** para **Aplicativos**.
3. Na primeira abertura, autorize em **Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim**. O app ainda não tem a notarização paga da Apple.
4. Informe o nome do Mac, clique em **Vincular este Mac** e crie sua conta no navegador. Guarde o **código de recuperação**: o serviço não envia e-mails.

Para conferir o download, baixe também o `.sha256` e rode `shasum -a 256 -c Idle-Hub-<versão>-macos-arm64.dmg.sha256`. Notas e atualização: [`docs/release/mvp-dmg.md`](docs/release/mvp-dmg.md).

## Privacidade

- O servidor do hub guarda sua conta (e-mail e senha com hash) e os Macs vinculados. Contas de jogo, saves e histórico não vão para ele.
- Senhas de jogos ficam só nas Chaves locais, fora do iCloud.
- Depois do vínculo, o app funciona mesmo com o servidor fora do ar.

## Compatibilidade de jogos

Você pode abrir **qualquer URL HTTPS** pelo botão **`+`** (`⌘T`). Resumo dos jogos validados no MVP:

| Jogo | URL | Status no catálogo | Observações |
| --- | --- | --- | --- |
| **Evolve Idle** | `https://pmotschmann.github.io/Evolve/` | Validado (4 contas simultâneas) | Web Worker ativo na barra de menus, saves independentes persistidos, ~9,3% de 1 núcleo CPU e ~603 MiB RAM com 4 sessões. |
| **Trimps** | `https://trimps.github.io/` | Validado (4 contas simultâneas) | Perfis isolados, grade 2×2 e restauração completa após reinício. |
| **Foliary** | `https://foliary.com.br/` | Não testado (vínculo TopIdle verificado) | Ficha verificada no TopIdle com botão **Votar no TopIdle** no catálogo; validação completa de 4 sessões pendente. |
| **pokeAFK** | `https://pokeafk.io/` | Módulo dedicado | Central pokeAFK, Monitor de caçadas e lives. |
| **Outros jogos HTTPS** | Qualquer `https://...` | Suportado | Jogos com anti-bot/CAPTCHA rigoroso ou dependentes exclusivamente de `requestAnimationFrame` podem exigir interação manual ou reduzir cadência em segundo plano. |

Detalhes completos em [`docs/release/mvp-dmg.md`](docs/release/mvp-dmg.md).

## Compilar do código

Requer Rust (o CI usa a 1.100.1) e as ferramentas de linha de comando do Xcode.

```sh
git clone https://github.com/Guga2111/idle-hub-macos.git
cd idle-hub-macos
./scripts/package-dmg.sh --unsigned-local   # gera o .dmg em dist/
```

Para apontar o app para o seu próprio servidor, defina `IDLE_HUB_DEFAULT_URL="https://idlehub.seudominio.com"` ao compilar.

## Estrutura do repositório

| Diretório / Arquivo | Descrição |
| --- | --- |
| `app/` | Aplicativo nativo macOS em Rust (`AppKit` + `WebKit` + `SQLite` + `Keychain` + `UNUserNotificationCenter`), `Info.plist`, `entitlements.plist` e suítes E2E. |
| `server/` | Serviço web de autenticação, recuperação sem e-mail e vínculo de dispositivos em Rust (`Axum` + `PostgreSQL` + `SQLx`) e `Dockerfile`. |
| `deploy/` | `docker-compose.yml`, `.env.example` e modelo de proxy reverso Nginx para a VPS. |
| `scripts/` | Automação de deploy do servidor (`scripts/deploy.sh`) e empacotamento macOS `.app`/`.dmg` (`scripts/package-dmg.sh`). |
| `.github/workflows/` | CI unificado (`ci.yml`), deploy manual na VPS (`deploy.yml`) e build/assinatura/notarização/release do `.dmg` (`release-dmg.yml`). |
| `docs/` | Desenho do produto (`docs/plans/`), mockups e capturas de interface (`docs/design/`), notas de release (`docs/release/`), runbooks operacionais (`docs/runbooks/`) e relatórios de validação (`docs/validation/`). |

## Contribuir

Issues e pull requests são bem-vindos. Antes de abrir um PR, rode em `app/` (e em `server/`, se mexer nele):

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Os testes do servidor usam PostgreSQL: defina `TEST_DATABASE_URL="postgres://idlehub:senha@127.0.0.1:5432/idlehub"` e `CI_REQUIRE_POSTGRES=1`.

Os commits seguem o padrão [Conventional Commits](https://www.conventionalcommits.org/pt-br/). Achou uma falha de segurança? Abra uma issue pedindo um contato privado, sem os detalhes da falha.

## Documentação

- [Notas de release e compatibilidade (`docs/release/mvp-dmg.md`)](docs/release/mvp-dmg.md)
- [Runbook de build, assinatura, notarização e publicação do `.dmg` (`docs/runbooks/release-dmg.md`)](docs/runbooks/release-dmg.md)
- [Runbook de deploy manual do servidor na VPS (`docs/runbooks/deploy-vps.md`)](docs/runbooks/deploy-vps.md)
- [Desenho da primeira versão (`docs/plans/2026-12-13-idle-hub-macos-design.md`)](docs/plans/2026-12-13-idle-hub-macos-design.md)

## Licença

O código é distribuído sob a [licença MIT](LICENSE).

O Idle Hub é um projeto independente, sem vínculo com pokeAFK, TopIdle, Twitch, Kick ou os demais jogos citados. Nomes, marcas, imagens e dados de jogos pertencem aos seus donos e não são cobertos pela licença MIT.
