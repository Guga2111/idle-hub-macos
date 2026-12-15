# Validação #268 — Votação no TopIdle e ranking mensal no catálogo

**Data:** 15/12/2026  
**Tarefa Oriens:** #268 (Projeto 5 — Idle Hub para macOS)  
**SHA base:** `7cffd36` (`main`, com o catálogo da #267 mergeado)  
**Documentos de referência:**  
- [Desenho — Catálogo e votação no TopIdle](../plans/2026-12-13-idle-hub-macos-design.md#catálogo-e-votação-no-topidle)  
- [Validação #267 parte 1/2 — catálogo no servidor](2026-12-15-catalogo-servidor.md) · [parte 2/2 — catálogo no app](2026-12-15-catalogo-app.md)  
- TopIdle: [Integração](https://topidle.com/integracao.html) · [Ranking mensal](https://topidle.com/jogos-idle-lancados)

A primeira entrega (PR #3) alterou só o app (`app/`) e a documentação: o campo `topidle_slug` já existia no catálogo publicado, mas nenhum jogo do catálogo tinha identificador confirmado no TopIdle (seção 2). A segunda entrega (seção 6) adiciona ao catálogo do servidor o **Foliary**, primeiro jogo com vínculo TopIdle conferido.

---

## 1. Resumo da entrega

- **Link oficial de votação (`app/src/topidle.rs`):** a [documentação de integração do TopIdle](https://topidle.com/integracao.html) define o botão de voto como `https://topidle.com/jogo/<id-do-jogo>?votar=1`. O parâmetro `votar=1` inicia o voto ao abrir a página, e o usuário só confirma no próprio TopIdle. `topidle_vote_url(slug)` monta exatamente esse link a partir do identificador do jogo.
- **Sem dados de conta no link:** o TopIdle aceita também `playerIdentifier` (ID, nick ou código de voto do jogador). O hub **não** envia esse parâmetro nem qualquer outro dado de conta de jogo, perfil, dispositivo ou usuário do hub: o link carrega só o identificador do jogo.
- **Guarda antes do navegador (`validate_topidle_link`):** todo link do TopIdle passa por essa função antes do `NSWorkspace.openURL`. Ela só aceita:
  - `https://topidle.com/jogo/<slug>?votar=1`;
  - `https://topidle.com/jogos-idle-lancados`.

  Rejeita esquema diferente de `https`, outro host (inclusive `www.topidle.com` e `topidle.com.evil.example`), porta explícita, usuário/senha, fragmento, outro caminho e qualquer parâmetro extra (`playerIdentifier`, `email`, `device` etc.).
- **Identificador validado na fronteira de confiança (`catalog.rs`):** o app aplica ao `topidle_slug` recebido a mesma regra do servidor: até 100 caracteres `a-z`, `0-9` e `-`, começando e terminando com letra ou dígito. Um catálogo com slug inválido não é aceito nem substitui a cópia local. `CatalogGame::card_actions()` diz quais ações a ficha oferece. **Votar no TopIdle** aparece só quando há link válido.
- **Interface AppKit (`macos_app.rs`):**
  - As fichas com vínculo mostram **Votar no TopIdle** abaixo de **Adicionar conta**. O clique abre o link do jogo daquela ficha no navegador padrão.
  - O topo do catálogo mostra **Ranking mensal do TopIdle ↗**, sempre visível, inclusive sem catálogo salvo. O botão abre `https://topidle.com/jogos-idle-lancados` no navegador padrão.
  - Os dois botões usam o mesmo `open_url_in_default_browser` (`NSWorkspace`) do vínculo do Mac. Nada abre dentro das abas de jogo.
- **Automação (`control.rs`):**
  - Comandos novos: `vote_on_topidle { game_id }` e `open_topidle_ranking`. Os dois respondem com `opened_url`.
  - O bloco `catalog` do `status` inclui `topidle_vote_url` por jogo e `topidle_ranking_url`.
  - Com `--capture-browser-url-for-testing`, o link é registrado sem abrir o navegador.

---

## 2. Vínculos TopIdle do catálogo

Em 15/12/2026 foram lidas a [documentação de integração](https://topidle.com/integracao.html) e o [ranking mensal](https://topidle.com/jogos-idle-lancados):

- O ranking tem `<link rel="canonical" href="https://topidle.com/jogos-idle-lancados">` e 163 jogos com link `/jogo/<id>`.
- O identificador de cada jogo é o trecho depois de `/jogo/`, por exemplo `sigma-project-poke-idle-57a09b`.

| Jogo do catálogo | No TopIdle? | `topidle_slug` |
| --- | --- | --- |
| Evolve Idle | Não listado no ranking | `null` |
| Trimps | Não listado no ranking | `null` |
| Foliary (catálogo `2026-12-15.2`, seção 6) | 9º do ranking mensal, ficha **Verificado** | `foliary-a-colonia-ganha-vida-ba190b` |

Evolve Idle e Trimps seguem com `topidle_slug: null` e sem **Votar no TopIdle**. Para outro jogo com vínculo:

1. Copiar o identificador exatamente como aparece em `https://topidle.com/jogo/<id>` no ranking ou no painel do jogo no TopIdle.
2. Publicar nova `version` do catálogo no servidor.
3. Validar o link pelo roteiro 4.1.

---

## 3. Validação automatizada

Executado localmente com Rust `1.100.1` (mesma versão do CI) em Apple Silicon, macOS 26.6:

| Comando (`app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `cargo test --locked` | Passou: 72 testes (63 anteriores + 9 novos) |

Testes novos ou ampliados:

- **`topidle::tests`**:
  - **Construção da URL por jogo:** cada jogo recebe o próprio link.
  - **URL só com o identificador do jogo:** `query_pairs == [("votar", "1")]`, sem usuário, senha ou fragmento.
  - **Slugs rejeitados:** `../`, `?playerIdentifier=`, `#`, `%2f`, maiúsculas, espaço, ponto, acento e tamanho acima do limite.
  - **Esquema e host inválidos rejeitados:** `http://`, `javascript:`, `file://`, `www.topidle.com`, `topidle.com.evil.example`, `topidle.com@evil.example`, credenciais, porta e espaço.
  - **Dados de conta rejeitados:** `playerIdentifier`, `email`, `device`, `votar=2`, voto sem `votar=1`, ranking com parâmetros, fragmento e caminhos fora dos dois links públicos.
- **`catalog::tests`**:
  - A ficha com vínculo oferece o link do jogo certo, e a ficha sem vínculo não oferece **Votar no TopIdle**, mas mantém **Adicionar conta**.
  - O catálogo publicado hoje não mostra a ação em nenhuma ficha.
  - Catálogo com `topidle_slug` inválido é rejeitado.
- **`control::tests`:** parsing de `vote_on_topidle` e `open_topidle_ranking`.

### Ponta a ponta no binário real

[`app/scripts/validate_catalog.py`](../../app/scripts/validate_catalog.py) ganhou a etapa 2, *Votar no TopIdle e ranking mensal*. Na primeira entrega, o serviço de catálogo local do script publicava Trimps com o identificador fictício `trimps-teste-a1b2c3`. Desde a seção 6, o script publica o próprio `server/assets/catalog.json` e verifica o vínculo real do Foliary.

```sh
cd app
cargo build --release --locked
python3 scripts/validate_catalog.py --bin target/release/idle-hub --out /tmp/catalogo-app.json
```

Resultado em 15/12/2026: **27 verificações passaram** (19 da #267 + 8 novas):

- A ficha com vínculo expõe `https://topidle.com/jogo/trimps-teste-a1b2c3?votar=1`.
- A ficha sem vínculo (Evolve Idle) não oferece a ação, e o comando de voto para ela é recusado.
- **Votar no TopIdle** entrega ao navegador o link do jogo correto. O script confere esquema `https`, host `topidle.com`, parâmetros apenas `votar=1` e ausência de fragmento.
- O ranking mensal entrega `https://topidle.com/jogos-idle-lancados`.
- Com o app reaberto e o serviço do hub fora do ar, **Votar no TopIdle** continua funcionando a partir da lista salva.

---

## 4. Roteiro manual pendente (Mac com interface)

Depende de um Mac com interface, navegador padrão configurado e o app empacotado deste PR. Não foi executado nesta entrega.

**Pré-requisitos:**

- `.dmg` ou `cargo build --release` deste PR, e Mac vinculado ao serviço do hub.
- Catálogo `2026-12-15.2` ou mais novo (seção 6): o Foliary tem vínculo, e Evolve Idle e Trimps têm `topidle_slug: null`. Até o deploy do servidor, use um servidor local da `main` ou o serviço local do script `validate_catalog.py`, com o app iniciado com `--hub-url` apontando para ele.

### 4.1 Abrir a votação do jogo correto

1. Abrir o catálogo (`⌘K`). A ficha com vínculo deve mostrar **Votar no TopIdle** abaixo de **Adicionar conta**.
2. Passar o mouse sobre **Votar no TopIdle**. A dica deve dizer "Abrir a votação de <nome do jogo> no TopIdle pelo navegador padrão".
3. Clicar em **Votar no TopIdle**:
   - o navegador padrão do macOS, e não uma aba do hub, deve abrir `https://topidle.com/jogo/<id>?votar=1` na página **do jogo daquela ficha**;
   - o TopIdle deve pedir só a confirmação de que o usuário é humano.
4. Conferir no histórico do navegador ou na barra de endereço, antes que o TopIdle limpe os parâmetros, que o link tem apenas `votar=1`: sem nick, e-mail, `playerIdentifier` ou identificador do Mac ou da conta.
5. Confirmar o voto no próprio TopIdle. Nada deve mudar no hub, e as abas de jogo devem seguir rodando.
6. Repetir com o app reaberto e o serviço do hub fora do ar. O link deve continuar abrindo a partir da lista salva.

**Esperado:** a votação abre o jogo certo e o voto só é concluído pelo usuário no TopIdle.

### 4.2 Ficha sem vínculo

1. Nas fichas com `topidle_slug: null` (Evolve Idle e Trimps), conferir que **não** há **Votar no TopIdle**. Devem aparecer apenas **Adicionar conta** e o uso do jogo.

### 4.3 Ranking mensal completo

1. No topo do catálogo, clicar em **Ranking mensal do TopIdle ↗**.
2. O navegador padrão deve abrir `https://topidle.com/jogos-idle-lancados` com o ranking do mês.
3. Repetir sem catálogo salvo, com um estado novo e o serviço do hub fora do ar. O botão continua visível e funcional.

### 4.4 Abrir o jogo pelo catálogo (regressão da #267)

1. Na mesma ficha com vínculo, clicar em **Adicionar conta**. O formulário de nova aba deve abrir com a URL oficial e o nome do jogo.
2. Informar um nome e clicar em **Abrir jogo**. O jogo deve abrir em aba isolada no hub, agrupado pelo nome do jogo.
3. Conferir que **Votar no TopIdle** não alterou a contagem "N/4 sessões ativas" da ficha.

### 4.5 Teclado e acessibilidade

1. Com o VoiceOver (`⌘F5`), conferir que **Ranking mensal do TopIdle ↗** e **Votar no TopIdle** são lidos como botões com o rótulo visível.

---

## 5. Limitações conhecidas

- O identificador TopIdle de cada jogo é curado à mão no catálogo do servidor. O hub não consulta a API do TopIdle e não sabe se o voto foi concluído.
- O TopIdle permite um voto por jogador no período definido por ele. O hub apenas abre a página, sem controle próprio de cota.
- O link do ranking é fixo no app (`TOPIDLE_RANKING_URL`). Se o TopIdle mudar o endereço, é preciso uma nova versão do app.

---

## 6. Foliary com votação no TopIdle (segunda entrega da #268)

**SHA base:** `f8e7435` (`main`)

### 6.1 Escolha do jogo e fonte

Em 15/12/2026 foi lido o [ranking mensal](https://topidle.com/jogos-idle-lancados): `ItemList` com 162 jogos e `canonical` `https://topidle.com/jogos-idle-lancados`. Os primeiros colocados são, na maioria, jogos derivados de franquias de terceiros (Poke, Ragnarok, Tibia, Digimon). O **Foliary** é o primeiro jogo de marca própria e de navegador do topo, em 9º lugar:

| Evidência | Valor observado |
| --- | --- |
| Ficha no TopIdle | `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b` (`canonical` igual, `data-game-id="foliary-a-colonia-ganha-vida-ba190b"`) |
| Situação da ficha | **Verificado** (reivindicada pela equipe do jogo), *Lançado*, categoria *Estratégia e simulação*, com recompensa por voto |
| Plataforma | Descrição da ficha: "Jogue no navegador em português, inglês e espanhol" |
| URL oficial | `https://topidle.com/go/foliary-a-colonia-ganha-vida-ba190b` → `302` para `https://foliary.com.br/?utm_source=topidle&…`. O catálogo usa `https://foliary.com.br/`, sem os parâmetros de campanha |
| Site oficial | `https://foliary.com.br/` responde `200` por HTTPS, com HSTS, e tem o título "Foliary — A colônia ganha vida" |

**Identificador correto:** o ranking tem uma segunda ficha, `foliary-c74352` (110ª). Ela não é reivindicada ("Equipe ausente"), não é verificada e tem 8 votos no mês. O `/go/` dela não leva ao site do jogo. O catálogo usa a ficha verificada, cujo `/go/` aponta para o site oficial: `foliary-a-colonia-ganha-vida-ba190b`.

### 6.2 Ficha no catálogo (`server/assets/catalog.json`, versão `2026-12-15.2`)

| Campo | Valor |
| --- | --- |
| `id` | `foliary` |
| `name` / `category` | `Foliary` / `Estratégia` |
| `url` | `https://foliary.com.br/` |
| `compatibility` | `nao_testado`, `tested_at: null`. O Foliary ainda não passou pelo roteiro de 4 sessões, segundo plano e restauração no Mac. A nota registra só a fonte (ranking do TopIdle, ficha verificada). |
| `topidle_slug` | `foliary-a-colonia-ganha-vida-ba190b` |

Os testes do app passam a ler o próprio `server/assets/catalog.json` (`include_str!`, só em `#[cfg(test)]`). Antes eles usavam uma cópia manual, que podia divergir. O `validate_catalog.py` também publica o arquivo real.

### 6.3 Link oficial aberto no navegador

`https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` foi aberto no Chrome em 15/12/2026:

- `curl`: `200`, sem redirecionamento, `canonical` da ficha do Foliary.
- No navegador, a página do Foliary abre direto no diálogo do voto, **"Receber recompensa pelo voto?"**. O campo *ID da colônia* está vazio, porque o link não leva dado de conta, e o voto espera a ação do usuário (**Autorizar e votar** ou **votar sem recompensa**). O TopIdle retira `votar=1` da barra de endereço.
- Nenhum botão foi clicado. A confirmação do voto fica com o usuário.

### 6.4 Validação automatizada

Rust `1.100.1`, Apple Silicon, macOS 26.6:

| Comando | Resultado |
| --- | --- |
| `server`: `cargo fmt --check` | Passou |
| `server`: `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `server`: `cargo test --locked` | Passou: 52 testes. `embedded_catalog_is_valid_and_has_only_documented_results` exige o Foliary como único vínculo e com status `nao_testado` |
| `app`: `cargo fmt --check` | Passou |
| `app`: `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `app`: `cargo test --locked` | Passou: 85 testes. `published_catalog_offers_vote_only_on_the_linked_game` cobre a ficha do Foliary e as fichas sem vínculo |
| `app`: `cargo build --release --locked` + `python3 scripts/validate_catalog.py --bin target/release/idle-hub --out <tmp>` | **29 verificações passaram**, com estado isolado em diretório temporário e serviço de Chaves próprio |

Verificações da etapa 2 do script sobre o catálogo real:

- **Votar no TopIdle** do Foliary entrega `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` com esquema `https`, host `topidle.com`, parâmetros apenas `votar=1` e sem fragmento.
- Evolve Idle e Trimps não oferecem a ação, e o comando de voto para jogo sem vínculo é recusado.
- **Adicionar conta** do Foliary abre o formulário de nova aba. Enviado, ele cria a conta com `https://foliary.com.br/` no grupo *Foliary*.
- O ranking mensal abre `https://topidle.com/jogos-idle-lancados`.
- Com o app reaberto e o serviço fora do ar, o voto do Foliary continua disponível pela lista salva.

### 6.5 Depende do deploy e da publicação

- **Deploy do servidor na VPS** (fora do escopo): até lá, `GET /api/v1/catalog` em produção continua servindo a versão `2026-12-15.1`, sem o Foliary. Depois do deploy, o roteiro da [validação do catálogo no servidor](2026-12-15-catalogo-servidor.md) deve mostrar `version` `2026-12-15.2` e um `ETag` novo.
- **Release do app:** não é necessária para a ficha nova, porque apps que já leem o catálogo com `topidle_slug` (PR #3) recebem o Foliary pelo serviço. A conferência visual no Mac (seção 4) depende de um `.dmg` publicado ou de um build local.
- **Compatibilidade:** o Foliary segue `nao_testado` até um teste no Mac seguindo o roteiro das validações #260 a #262.
