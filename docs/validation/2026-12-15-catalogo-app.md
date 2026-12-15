# Validação #267 (parte 2/2) — Catálogo no app: cache local, exibição e Adicionar conta

**Data:** 15/12/2026  
**Tarefa Oriens:** #267 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `ed482b5` (`main`, com a parte 1/2 mergeada)  
**Documentos de referência:**  
- [Desenho da primeira versão — Catálogo e votação no TopIdle](../plans/2026-12-13-idle-hub-macos-design.md#catálogo-e-votação-no-topidle)  
- [Validação #267 parte 1/2 — catálogo publicado pelo servidor](2026-12-15-catalogo-servidor.md)

Esta parte cobre apenas o app (`app/`). O servidor não foi alterado. O botão **Votar no TopIdle** e o ranking ficam para a #268.

---

## 1. Resumo da entrega

- **Cliente do catálogo (`hub_client.rs`, `catalog.rs`):** `HubApiClient::fetch_catalog` consulta `GET /api/v1/catalog` sem credencial. Quando há cópia local, envia o `ETag` guardado em `If-None-Match` e ignora o cache HTTP do sistema. Respostas `200` com catálogo válido viram versão nova, `304` confirma a cópia local, e qualquer outra resposta (`5xx`, `4xx`, `429`, HTML de proxy ou portal cativo, JSON inválido, rede fora) conta como indisponibilidade.
- **Validação no app (fronteira de confiança):** o app valida de novo o catálogo recebido. A URL oficial passa pela mesma política das abas (`validate_game_url`: só `https://`, sem credenciais), os ids precisam ser únicos e os textos não podem ter caracteres de controle nem passar dos limites do servidor. Um catálogo inválido não substitui a cópia local. Campos novos publicados pelo servidor são ignorados, e um status de compatibilidade desconhecido aparece como "Compatibilidade não informada". Assim, versões antigas do app continuam lendo catálogos novos.
- **Persistência (`storage.rs`):** tabela `catalog_snapshot` de linha única (`version`, `etag`, `body`, `fetched_at`, `checked_at`) no SQLite local. `PRAGMA user_version` passou de 2 para 3. A migração é aditiva (`CREATE TABLE IF NOT EXISTS`) e preserva grupos, contas e histórico. Uma versão anterior do app abre o mesmo banco sem problemas, porque ignora a tabela nova.
- **Fallback (`hub.rs`):** `HubManager::apply_catalog_fetch` grava a versão nova, registra a confirmação (`304`) ou, se o serviço falhou, devolve a última lista armazenada marcada como `Unavailable { reason }`. A consulta roda em uma thread própria, com o resultado entregue ao thread principal pelo mesmo canal do vínculo do Mac. Ela nunca bloqueia a interface. O app atualiza o catálogo ao abrir, ao abrir o painel e pelo botão **Atualizar**.
- **Interface AppKit (`macos_app.rs`):**
  - Painel **Catálogo de jogos** aberto pelo botão da barra lateral, pelo menu **Abas → Catálogo de jogos** ou por `⌘K`. `Esc` volta ao jogo.
  - Cada ficha mostra nome, categoria, URL oficial (selecionável), compatibilidade com a data do teste no Mac, as observações e o uso atual do jogo ("2/4 sessões ativas" ou "4/4 ativas · limite atingido").
  - O cabeçalho mostra versão, quantidade de jogos e há quanto tempo a lista foi recebida. Se o serviço estiver indisponível, uma linha discreta avisa que a lista exibida é a última salva neste Mac e pode estar desatualizada.
- **Adicionar conta:** abre o formulário normal de nova aba com a URL oficial e o nome do jogo preenchidos, com o foco no nome da conta. O envio passa por `HubManager::open_new_tab`, o mesmo caminho do `+`. Por isso valem a mesma validação de URL, o mesmo perfil isolado, o mesmo agrupamento por origem e o mesmo limite de 4 sessões simultâneas por jogo, com a mesma mensagem. O botão do `+` de um grupo também passou a usar esse preenchimento (`NewTabPrefill`).
- **Estado dos painéis:** os dois booleanos `showing_new_tab` e `showing_history` viraram um único `MainOverlay` (`None | NewTab | History | Catalog`). Assim, no máximo um painel cobre o jogo, sem uma terceira flag para manter em sincronia.
- **Automação (`control.rs`):** novos comandos de controle `open_catalog_panel`, `close_catalog_panel`, `refresh_catalog` e `add_account_from_catalog { game_id, account_name?, submit? }`. O `status` passou a incluir o bloco `catalog`, e o atalho `⌘K` entrou no registro de atalhos sem conflitos.

---

## 2. Validação automatizada

Executado localmente com Rust `1.100.1` (mesma versão do CI) em Apple Silicon, macOS 26.6:

| Comando (`app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `cargo test --locked` | Passou: 63 testes (50 anteriores + 13 novos) |

Testes novos ou ampliados:

- **Parsing (`catalog::tests`):** formato publicado pelo servidor (parte 1/2), ida e volta pela serialização do cache, tolerância a campos novos e a status desconhecido, rejeição de URL `http://`, `javascript:`, `file://` e com credenciais, de lista vazia, id duplicado, nome em branco, data inválida e HTML no lugar de JSON. Também cobrem a classificação de `200`/`304`/`5xx`/`4xx`/`429`/portal cativo e a formatação de datas e tempo decorrido.
- **Persistência (`storage::tests`):** a última versão sobrevive a fechar e reabrir o banco; `304` sem cópia local não cria nada; uma versão nova substitui a anterior; cache corrompido vira erro de armazenamento, sem pânico; um banco v2 existente é atualizado para v3 preservando as contas.
- **Fallback (`hub::tests::catalog_flow::keeps_last_catalog_available_while_the_service_is_down`):** com um serviço simulado que registra o `If-None-Match`, cobre o primeiro uso offline (nada a exibir, com motivo), o `200` com `ETag` gravado e o `304` com revalidação. Depois, com o app reaberto e o serviço fora do ar ou devolvendo JSON inválido, a última lista continua consultável e **Adicionar conta** segue funcionando.
- **Limite por jogo no fluxo do catálogo (`hub::tests::catalog_flow::adding_accounts_from_catalog_respects_the_per_game_limit`):** uma conta aberta manualmente na mesma origem conta no limite. Três contas entram pelo catálogo, e a quinta sessão simultânea é bloqueada com o **mesmo** `HubError` e a mesma mensagem da aba manual. Outro jogo do catálogo continua liberado, e encerrar uma sessão libera a vaga.
- **`control::tests` e `layout::tests`:** novos comandos de controle e `⌘K` sem conflito com os atalhos existentes.

### Ponta a ponta no binário real

[`app/scripts/validate_catalog.py`](../../app/scripts/validate_catalog.py) executa `target/release/idle-hub` (AppKit + WebKit + SQLite) contra um serviço de catálogo local com o mesmo formato, `ETag` e `304` do servidor. O estado fica isolado em um diretório temporário, e o script usa um serviço de Chaves próprio, sem tocar no vínculo real do Mac:

```sh
cd app
cargo build --release --locked
python3 scripts/validate_catalog.py --bin target/release/idle-hub --out /tmp/catalogo-app.json
```

Resultado em 15/12/2026: **19 verificações passaram**:

- Na primeira abertura, o app grava a versão, a lista e o `ETag`. Ao abrir o painel, ele revalida com `If-None-Match`, e o `304` mantém a lista.
- **Adicionar conta** abre o formulário de nova aba. Quatro contas de Evolve Idle abrem com a URL oficial no mesmo grupo. A quinta é recusada com `Limite de 4 sessões simultâneas atingido para "Evolve Idle" (4/4 ativas). Encerre uma sessão deste jogo antes de abrir outra.`, a mesma mensagem recebida pela aba manual, e Trimps continua liberado.
- Com o serviço em `503`, a última lista continua consultável.
- Com o app reaberto e o serviço desligado, a lista salva é exibida com o motivo da indisponibilidade e **Adicionar conta** continua funcionando.

Também foi feita uma conferência visual local, com a janela visível e capturas por `screencapture`, do painel com o limite atingido, do formulário preenchido pela ficha e do aviso de lista possivelmente desatualizada. A conferência corrigiu a largura do botão **Voltar ao jogo** no cabeçalho do painel.

---

## 3. Roteiro manual pendente (Mac com interface)

Depende de um Mac com o app empacotado, vínculo real com o serviço do hub em produção e interação pela interface. Não foi executado nesta entrega.

**Pré-requisitos:** `.dmg` gerado a partir deste PR, Mac vinculado à conta do Idle Hub e servidor da parte 1/2 publicado (`GET /api/v1/catalog` respondendo `200` com `ETag`, conforme o roteiro da parte 1/2).

### 3.1 Abrir conta pelo catálogo

1. Abrir o Idle Hub e pressionar `⌘K` (ou clicar em **Catálogo de jogos** na barra lateral, ou usar **Abas → Catálogo de jogos**).
2. Conferir que cada ficha mostra nome, categoria, URL oficial, compatibilidade com a data do teste e observações, e que o cabeçalho mostra a versão publicada (`2026-12-15.1`) e "recebida agora".
3. Na ficha **Evolve Idle**, clicar em **Adicionar conta**. O formulário de nova aba deve abrir com `https://pmotschmann.github.io/Evolve/` e `Evolve Idle` preenchidos e o cursor no nome da conta.
4. Informar um nome e clicar em **Abrir jogo**. A aba deve abrir em perfil isolado, agrupada em Evolve Idle na barra lateral.
5. Voltar ao catálogo (`⌘K`) e conferir "1/4 sessões ativas" na ficha.

**Esperado:** mesma experiência do botão `+`, sem passos extras.

### 3.2 Limite por jogo

1. Repetir 3.1 até a ficha mostrar "4/4 ativas · limite atingido".
2. Clicar de novo em **Adicionar conta** e enviar o formulário.
3. Conferir a mensagem no formulário: `Limite de 4 sessões simultâneas atingido para "Evolve Idle" (4/4 ativas). Encerre uma sessão deste jogo antes de abrir outra.`
4. Encerrar uma conta de Evolve Idle (`⌘⇧W` ou `×` na barra lateral), voltar ao catálogo e conferir "3/4". Depois, **Adicionar conta** deve abrir a quinta conta.
5. Com Evolve Idle em 4/4, adicionar uma conta de **Trimps** pelo catálogo. Deve abrir normalmente, porque o limite é por jogo.

### 3.3 Uso offline

1. Com o catálogo já recebido, desligar o Wi-Fi (ou bloquear o domínio do hub).
2. Abrir o catálogo. A lista deve continuar aparecendo, com a linha discreta "Serviço do Idle Hub indisponível. Exibindo a última lista salva neste Mac (confirmada há …); ela pode estar desatualizada."
3. Sair do app (`⌘Q`), reabrir ainda offline e abrir o catálogo. A mesma lista deve aparecer com o aviso.
4. Ainda offline, clicar em **Adicionar conta** em Trimps. O formulário deve abrir e a conta ser criada; o jogo só carrega quando a rede voltar.
5. Religar a rede e clicar em **Atualizar**. O aviso deve sumir e o cabeçalho mostrar a confirmação recente.

### 3.4 Teclado e acessibilidade

1. No catálogo, o foco inicial fica em **Voltar ao jogo**, e `Tab` alterna com **Atualizar**. `Esc` deve fechar o painel. Na barra lateral, `Tab` deve passar por **Histórico de sessões** e **Catálogo de jogos**.
2. Com o VoiceOver (`⌘F5`), conferir que nome, categoria, URL, compatibilidade e **Adicionar conta** de cada ficha são lidos.

---

## 4. Limitações conhecidas

- O catálogo é atualizado ao abrir o app, ao abrir o painel e pelo botão **Atualizar**, sem consulta periódica em segundo plano. Com `ETag`, cada revalidação sem mudança custa um `304` sem corpo.
- As observações longas são exibidas em até 4 linhas na ficha. O texto completo aparece na dica (tooltip) do campo.
- Os cartões são montados com AppKit puro, sem medição de texto. A altura das observações é estimada pela quantidade de caracteres.
