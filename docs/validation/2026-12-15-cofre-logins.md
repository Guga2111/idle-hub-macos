# Validação #269 — Cofre local de logins nas Chaves do macOS

**Data:** 15/12/2026  
**Tarefa Oriens:** #269 (Projeto 5 — Idle Hub para macOS)  
**SHA base:** `fb10ba3` (`main`, com a #268 mergeada)  
**Documentos de referência:**  
- [Desenho — Cofre de logins](../plans/2026-12-13-idle-hub-macos-design.md#cofre-de-logins)  
- Apple: [Restricting keychain item accessibility](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility) · [LocalAuthentication](https://developer.apple.com/documentation/localauthentication)

Esta entrega altera só o app (`app/`) e a documentação. O servidor não mudou.

---

## 1. Resumo da entrega

- **Um item das Chaves por conta de jogo (`keychain.rs`, `MacOsGameLoginStore`):** `kSecClassGenericPassword` no serviço `com.idlehub.macos.game-login` (`--login-vault-service` para testes) com `kSecAttrAccount` = id persistente da conta.
  - A senha fica só em `kSecValueData`. Usuário e nota ficam em `kSecAttrGeneric`, que o app lê sem tocar na senha.
  - O item é criado com `kSecAttrSynchronizable = false` no Keychain de login local: fica só neste Mac e fora do iCloud.
  - O mesmo código Security.framework (`GenericPasswordItem`) passou a servir também à credencial de vínculo.
- **Domínio testável (`login_vault.rs`):**
  - `LoginVault` valida o formulário: usuário obrigatório, limites de tamanho e sem caracteres de controle. A senha mantém espaços.
  - Editar com a senha em branco mantém a senha salva. Um login novo exige senha.
  - `reveal_password` só funciona com um `LocalAuthGrant`, emitido no retorno bem-sucedido de `LAContext.evaluatePolicy`. Cada grant serve a uma leitura, e cada revelação ou cópia pede nova autenticação.
  - Tipos com segredo (`GameLoginDraft`, `GameLoginDetails`, `RevealedPassword`) têm `Debug` mascarado. As mensagens de erro não repetem dados do login.
- **Interface nativa (`macos_app.rs`):**
  - **🔑** em cada conta da sidebar (opaco quando há login salvo) e **Abas → Cofre de login da conta atual** (`⌘⇧L`).
  - O cartão tem usuário, senha (`NSSecureTextField`), nota, **Revelar/Ocultar senha**, **Copiar senha**, **Excluir login**, **Fechar** (`Esc`) e **Salvar** (`Return`).
  - **Revelar** e **Copiar** chamam `LAContext` com `deviceOwnerAuthentication` (Touch ID ou senha do Mac).
  - A senha copiada vai marcada como `org.nspasteboard.ConcealedType` e é apagada após 60 s se a área de transferência não mudou.
  - Fechar o painel, trocar de painel ou esconder a janela apaga a senha revelada e cancela a autenticação pendente.
- **Exclusão coerente:** excluir a conta de jogo pela sidebar pede confirmação (`NSAlert`) quando há login salvo. O login sai do Keychain **antes** da conta sair do SQLite. Se o Keychain falhar, a conta é mantida e nada fica órfão. **Excluir login** mantém a conta.
- **Sem autopreenchimento:** o cofre não injeta nada na WebView. O usuário digita ou cola no formulário do jogo.
- **Fora do SQLite, dos logs e do hub:**
  - Nenhuma tabela ou coluna nova: quais contas têm login vem do Keychain ao abrir o app.
  - O cofre não registra histórico, não notifica, não escreve em stderr e não chama `hub_client`.
- **Automação (`control.rs`):**
  - Comandos `open_login_panel`, `close_login_panel`, `save_game_login`, `delete_game_login` e `request_game_login_secret` (`reveal`/`copy`).
  - O `status` ganhou o bloco `login_vault` com contas com login, painel, senha revelada (sim/não), autenticação pendente e aviso. A senha nunca volta pelo socket.

---

## 2. Validação automatizada

Executado localmente com Rust `1.100.1` (mesma versão do CI) em Apple Silicon:

| Comando (`app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `cargo test --locked` | Passou: 78 testes (72 anteriores + 6 novos) |

Testes novos ou ampliados:

- **`login_vault::tests`** (backend em memória):
  - ciclo salvar, ler, editar mantendo a senha, trocar a senha, revelar e excluir (idempotente);
  - validação: login novo sem senha, usuário vazio, controle, quebra de linha na senha e limites;
  - índice reconstruído a partir do backend;
  - `Debug` e mensagens de erro sem usuário, senha ou nota;
  - **SQLite:** hub real em arquivo (abrir contas, selecionar, histórico, encerrar e excluir a conta com o login). Os arquivos `.sqlite3`, `-wal` e `-shm` não contêm nenhum dos segredos.
- **`keychain::tests`:** ciclo real no Security.framework (salvar, ler usuário sem senha, editar preservando a senha, trocar a senha e excluir), com serviço aleatório. Fora de uma sessão com Keychain o teste é pulado, a menos que `CI_REQUIRE_MACOS_KEYCHAIN=1`. Localmente passou com essa variável.
- **`control::tests`:** parsing dos comandos novos; o `Debug` de `save_game_login` não mostra os dados.
- **`config::tests`:** `--login-vault-service`.

### Ponta a ponta no binário real

```sh
cd app
cargo build --release --locked
python3 scripts/validate_login_vault.py --bin target/release/idle-hub --out /tmp/cofre.json
```

Resultado em 15/12/2026: **20 verificações passaram**. O script usa segredos aleatórios e serviços de Chaves próprios, e no fim remove os itens que criou:

- O item aparece no Keychain (`security find-generic-password` sem `-w`). Editar sem senha mantém a senha, e um login novo sem senha é recusado sem criar item.
- Ao reabrir, as contas com login vêm do Keychain.
- Excluir a conta remove o item. Excluir só o login mantém a conta.
- Nenhum segredo apareceu em:
  - qualquer arquivo do diretório de estado;
  - stdout e stderr do app;
  - todas as requisições recebidas pelo serviço do hub local;
  - `log show --predicate 'process == "idle-hub"'`.

---

## 3. Roteiro manual pendente (Mac com interface)

Precisa de alguém no Mac para Touch ID ou senha. Não foi executado nesta entrega. Use dados de teste, nunca um login real.

> A revalidação da seção 5 cobriu sem operador o que não depende de aprovar o prompt: 3.1 (exceto o Acesso às Chaves visual), o pedido e o cancelamento de 3.2, 3.3 pelo socket e 3.4. Continuam pendentes a aprovação com Touch ID ou senha, a colagem, a limpeza após 60 s, o gerenciador de área de transferência, os diálogos `NSAlert` e 3.5.

**Preparação:** app deste PR (`.dmg` ou `cargo build --release`), Mac vinculado e duas contas abertas de um jogo (ex.: Evolve Idle). Credencial de teste: usuário `teste.cofre`, senha `Cofre-Teste-269!`, nota `nota de teste`.

### 3.1 Salvar, consultar e editar

1. Clicar em **🔑** na conta 1. O cartão mostra jogo e conta, com os campos vazios e **Revelar**, **Copiar** e **Excluir** desativados.
2. Preencher e clicar em **Salvar**. Aparece "Login salvo nas Chaves deste Mac.", a senha some do campo e o 🔑 da conta fica opaco.
3. Fechar e reabrir o cofre: usuário e nota aparecem, a senha não. O placeholder diz "Deixe em branco para manter a senha salva".
4. Mudar a nota e salvar com a senha em branco. Revelar (3.2) ainda mostra `Cofre-Teste-269!`.
5. Abrir **Acesso às Chaves** e buscar `Idle Hub — Login de conta de jogo`. A conta do item é o id da conta de jogo, e o item está em **login** (local), não em **iCloud**.

### 3.2 Autenticação local ao revelar e copiar

1. **Revelar senha:** o macOS pede Touch ID ou senha ("Idle Hub está tentando revelar a senha salva da conta…"). **Cancelar** mostra "Autenticação cancelada" e nada é revelado.
2. Repetir e autenticar: a senha aparece ao lado dos botões, e o botão vira **Ocultar senha**. Fechar o cofre ou esconder a janela (`⌘W`) apaga a senha da tela.
3. **Copiar senha:** pede autenticação de novo. Colar no TextEdit confere o valor. Após 60 s sem copiar outra coisa, a área de transferência fica vazia.
4. Com um gerenciador de área de transferência que respeite `org.nspasteboard.ConcealedType` (ex.: Maccy), conferir que a senha não entra no histórico dele.
5. Conferir que o cofre não preenche o jogo: digitar ou colar no formulário de login do jogo é sempre manual.

### 3.3 Excluir login e excluir conta

1. **Excluir login** pede confirmação. A conta continua na sidebar, o 🔑 fica translúcido e o item some do Acesso às Chaves.
2. Salvar de novo um login na conta 2, encerrar a sessão (×) e clicar em **⌫**. O macOS pergunta "Remover o perfil e o login salvo?". **Cancelar** mantém tudo. **Remover** apaga a conta e o item.

### 3.4 Inspeção de SQLite, logs e tráfego

1. Com o login salvo, rodar `grep -c 'Cofre-Teste-269' ~/Library/Application\ Support/IdleHub/*` e repetir para `teste.cofre` e `nota de teste`. O esperado é `0` em todos os arquivos, inclusive `-wal`.
2. No **Console**, filtrar por processo `idle-hub` durante 3.1 a 3.3 e buscar os três valores. Também rodar `log show --last 15m --predicate 'process == "idle-hub"' | grep -c 'Cofre-Teste'`. O esperado é `0`.
3. Tráfego do hub: iniciar o app com `--hub-url http://127.0.0.1:<porta>` apontando para um proxy local (ex.: `mitmproxy --mode reverse:https://<hub>`), refazer 3.1 a 3.3 e buscar os valores no fluxo capturado. O esperado é nenhuma ocorrência.
4. Conferir que nenhuma notificação do macOS e nenhuma entrada do **Histórico** (`⌘Y`) foram geradas pelo cofre.

### 3.5 Teclado e acessibilidade

1. `⌘⇧L` abre e fecha o cofre da conta selecionada. `Tab` percorre usuário, senha, Revelar, Copiar, nota, Excluir, Fechar e Salvar. `Return` salva e `Esc` fecha.
2. Com o VoiceOver, os botões são lidos pelo rótulo, e o campo de senha é anunciado como seguro.

---

## 4. Limitações conhecidas

- **Autenticação no app, não no item:** a proteção de acesso por item (`SecAccessControl` com presença do usuário) exige o Keychain de proteção de dados e o entitlement restrito `keychain-access-groups`, que pede provisioning profile. O app usa o Keychain de login (ver `entitlements.plist`), então quem exige autenticação é o app (`LAContext`) antes de ler a senha. Outro processo do mesmo usuário continua sujeito às regras de acesso do Keychain de login.
- **Builds sem Developer ID:** a lista de acesso do item é ligada à assinatura do binário. Depois de instalar uma versão ad-hoc nova, o macOS pode perguntar "Idle Hub quer usar informações confidenciais…" ao revelar ou copiar. Ler usuário e nota não dispara esse diálogo.
- A senha passa pela memória do processo como `String` comum enquanto é exibida ou copiada, sem zeragem explícita.
- O cofre fica só no Mac. Não há exportação, sincronização ou recuperação: perder o Keychain de login significa perder os logins.

---

## 5. Revalidação do cofre (15/12/2026)

**SHA validado:** `efa699d` (`main`, com #267, #268 e #270 mergeadas depois do cofre)  
**Ambiente:** macOS 26.6, Apple Silicon, sessão gráfica com Keychain de login desbloqueado, Rust `1.100.1`  
**Resultado:** nenhuma regressão encontrada. Nenhum código mudou, só este documento.

Credenciais descartáveis e aleatórias por execução. Cada processo usou estado (`--state-dir`) e socket próprios, serviços de Chaves exclusivos e um hub local que só registra as requisições. Ao final, `security dump-keychain | grep -c` pelos serviços de teste deu `0`: nenhum item de teste sobrou.

### 5.1 Comandos

| Comando (`app/`) | Resultado |
| --- | --- |
| `cargo build --release --locked` | Passou |
| `python3 scripts/validate_login_vault.py --bin target/release/idle-hub --out <tmp>/cofre.json` | **20/20 verificações passaram**, sem avisos |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked` | Passou: 85 testes, sem pular os dois testes reais de Keychain |

### 5.2 Alcance: backend real e backend de teste

| Etapa | Backend real (Security.framework + binário `idle-hub`) | Backend de teste (em memória) |
| --- | --- | --- |
| Salvar | `validate_login_vault.py` (item criado) e `keychain::tests` | `login_vault::tests` |
| Consultar usuário e nota sem a senha | `keychain::tests` (`details` sem ler a senha). Na sonda 5.3, os atributos do item trazem o usuário e não a senha, e reabrir o cofre lê o item sem erro | `login_vault::tests` |
| Editar mantendo ou trocando a senha | `keychain::tests` (confere a senha antes e depois). No script, editar sem senha é aceito e login novo sem senha é recusado | `login_vault::tests` |
| Ler a senha | `keychain::tests` (`password`, chamada direta ao store, sem `LAContext`) | `reveal_password` com `LocalAuthGrant` |
| Revelar e copiar pelo app | Sonda 5.3: o pedido chega ao `LAContext` real e é cancelado **sem aprovação**. A aprovação e a cópia efetiva continuam no roteiro manual | — |
| Excluir login e excluir a conta | `validate_login_vault.py` (item some, conta mantida ou removida junto) | `login_vault::tests` (idempotente) |
| Sem segredos no SQLite, nos logs e no hub | Script e sonda: estado, stdout e stderr, requisições ao hub e `log show` | `vault_cycle_leaves_no_secret_in_sqlite_files` (SQLite real em arquivo) |

### 5.3 Sonda de consulta e autenticação local (sem operador)

Sonda ad hoc, fora do repositório, que reaproveita as classes de `scripts/validate_login_vault.py` no binário release. Ela imprime só flags e contagens, nunca a área de transferência ou a senha. Ninguém aprovou o prompt, e ele não foi contornado: o app o cancelou ao fechar o painel ou trocar de conta.

- **Consultar:** `security find-generic-password -s <serviço> -a <conta>`, sem `-w`, encontrou o item em `~/Library/Keychains/login.keychain-db`, o Keychain local e não o iCloud. O item tem `desc` "Login de jogo guardado localmente pelo Idle Hub", o usuário em `gena` e nenhuma senha nos atributos. Reabrir o cofre pelo socket leu o item sem erro.
- **Copiar:** `request_game_login_secret` com `copy` foi aceito. O `status` mostrou `pending_auth_action: "copy"`, `password_revealed: false` e "Confirme sua identidade para copiar a senha.". O diálogo do macOS apareceu.
  - Um segundo pedido foi recusado: "Já há uma autenticação local em andamento.".
  - `close_login_panel` zerou o pedido pendente, a senha revelada e o aviso.
  - A área de transferência não continha nenhum segredo nem antes nem depois.
- **Revelar:** o pedido ficou pendente com `reveal`. Abrir o cofre de outra conta cancelou o pedido, sem revelar nada.
- **Pedidos inválidos:** a ação `export` foi recusada ("use reveal ou copy"). Em conta sem login, a resposta foi "Nenhum login salvo para esta conta.".
- **Segredos:** nenhum segredo no `status` completo, nos arquivos de estado, em stdout ou stderr, na requisição ao hub ou no `log show` do processo.

### 5.4 Dependências que continuam pendentes

- **Autenticação física:** aprovar com Touch ID ou senha do Mac, ver a senha revelada, colar a senha copiada, conferir a limpeza após 60 s e o `ConcealedType` num gerenciador de área de transferência (3.2, itens 2 a 4).
- **Interface com operador:** confirmações `NSAlert` de **Excluir login** e de **⌫** com login salvo (3.3), Acesso às Chaves visual (3.1.5), teclado e VoiceOver (3.5). Pelo socket, a exclusão não passa pelo diálogo.
- **`.dmg` publicado:** o único release, `v0.1.0` (`fcaa90d`), é anterior ao cofre (`dab386b`). Assim, nenhum `.dmg` publicado contém o cofre, e o diálogo de acesso ao Keychain de builds sem Developer ID (seção 4) só pode ser conferido num release futuro.
