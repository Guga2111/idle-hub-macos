# Validação #268 — Votação no TopIdle e ranking mensal no catálogo

**Data:** 15/12/2026  
**Tarefa Oriens:** #268 (Projeto 5 — Idle Hub para macOS)  
**SHA base:** `7cffd36` (`main`, com o catálogo da #267 mergeado)  
**Documentos de referência:**  
- [Desenho — Catálogo e votação no TopIdle](../plans/2026-12-13-idle-hub-macos-design.md#catálogo-e-votação-no-topidle)  
- [Validação #267 parte 1/2 — catálogo no servidor](2026-12-15-catalogo-servidor.md) · [parte 2/2 — catálogo no app](2026-12-15-catalogo-app.md)  
- TopIdle: [Integração](https://topidle.com/integracao.html) · [Ranking mensal](https://topidle.com/jogos-idle-lancados)

Esta entrega altera só o app (`app/`) e a documentação. O servidor não mudou: o campo `topidle_slug` já existe no catálogo publicado, e nenhum jogo do catálogo atual tem identificador confirmado no TopIdle (seção 2).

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

## 2. Vínculos TopIdle do catálogo (pendência)

Em 15/12/2026 foram lidas a [documentação de integração](https://topidle.com/integracao.html) e o [ranking mensal](https://topidle.com/jogos-idle-lancados):

- O ranking tem `<link rel="canonical" href="https://topidle.com/jogos-idle-lancados">` e 163 jogos com link `/jogo/<id>`.
- O identificador de cada jogo é o trecho depois de `/jogo/`, por exemplo `sigma-project-poke-idle-57a09b`.

| Jogo do catálogo | No TopIdle? | `topidle_slug` |
| --- | --- | --- |
| Evolve Idle | Não listado no ranking | `null` |
| Trimps | Não listado no ranking | `null` |

Por isso `server/assets/catalog.json` continua com `topidle_slug: null` nos dois jogos, e o app não mostra **Votar no TopIdle** em nenhuma ficha do catálogo publicado hoje.

**Pendência:** preencher `topidle_slug` quando um jogo do catálogo passar a constar no TopIdle, ou quando um jogo do TopIdle entrar no catálogo.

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

[`app/scripts/validate_catalog.py`](../../app/scripts/validate_catalog.py) ganhou a etapa 2, *Votar no TopIdle e ranking mensal*. O serviço de catálogo local do script publica Trimps com o identificador fictício `trimps-teste-a1b2c3`. Ele existe só no teste, para provar a montagem do link sem afirmar um vínculo real.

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
- Como o catálogo publicado não tem vínculos (seção 2), o passo 4.1 precisa de um catálogo de teste. Duas opções:
  - servidor local com `server/assets/catalog.json` alterado só na máquina de teste;
  - serviço local do script `validate_catalog.py`, com o app iniciado com `--hub-url` apontando para ele.

  O catálogo de teste deve ter dois jogos:
  - um jogo com `topidle_slug` de um jogo real do ranking, por exemplo `idledex`;
  - outro jogo com `topidle_slug: null`.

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

1. Na ficha com `topidle_slug: null` (e em Evolve Idle e Trimps no catálogo publicado), conferir que **não** há **Votar no TopIdle**. Devem aparecer apenas **Adicionar conta** e o uso do jogo.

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
