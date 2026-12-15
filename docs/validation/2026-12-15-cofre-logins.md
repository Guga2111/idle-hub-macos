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
