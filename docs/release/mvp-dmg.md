# Idle Hub para macOS — Notas da Release (`.dmg`)

Versão gratuita do **Idle Hub** para macOS (cumulativa pós-MVP): um hub nativo (AppKit + WebKit) para organizar múltiplas contas independentes de jogos idle de navegador, mantê-las ativas em segundo plano na barra de menus, acompanhar lives ao lado dos jogos e avisar pelo macOS quando uma conta exigir atenção.

---

## Novidades desta versão (`0.2.0` — cumulativa pós-MVP)

- **Catálogo curado de jogos (`⌘K`):** consulta `GET /api/v1/catalog` no serviço do hub com revalidação por `ETag`/`304`, mantém cache local em SQLite para consulta offline (com aviso discreto), exibe status e observações de compatibilidade testada e permite **Adicionar conta** respeitando o limite de 4 sessões simultâneas por jogo.
- **Votação oficial no TopIdle e ranking mensal:** fichas com vínculo verificado (como **Foliary**) exibem **Votar no TopIdle**, abrindo `https://topidle.com/jogo/<id>?votar=1` no painel lateral, ao lado do jogo, levando apenas o identificador do jogo (sem dados da conta, perfil ou dispositivo). O topo do catálogo também oferece **Ranking mensal do TopIdle** (`https://topidle.com/jogos-idle-lancados`), que abre no mesmo painel. **⌘+clique** em qualquer um dos dois abre o link no navegador padrão. O login no TopIdle (Discord ou Google) fica salvo entre aberturas, em um perfil WebKit próprio do painel, separado dos perfis de jogo.
- **Cofre local de logins nas Chaves do macOS (`⌘⇧L`):** salva usuário, senha e nota por conta de jogo exclusivamente no Keychain de login local (`com.idlehub.macos.game-login`, fora do iCloud e fora do SQLite), exige Touch ID ou senha do Mac (`LAContext`) para revelar ou copiar a senha, marca a cópia como oculta e limpa a área de transferência após 60 s, sem autopreenchimento na WebView.
- **Painel lateral de lives da Twitch e da Kick (`⌘⌥L`):** **Abrir canal** carrega a página oficial completa do canal, com chat, ao lado dos jogos, sem recarregar as sessões ativas; **Assistir** carrega só o player. Nada toca antes de um desses cliques. O painel usa o mesmo perfil persistente do TopIdle, então o login da Twitch e da Kick fica salvo (na Kick, inclusive com Google ou Apple). **⌘+clique** em **Abrir canal** ou **Assistir**, e o botão **Abrir no navegador**, abrem o canal no navegador padrão, que continua sendo o caminho quando a página não carrega no painel ou o canal tem restrição de idade. Links para outros sites vão para o navegador padrão.
- **Redesign de Foco e Grade e consumo de memória por aba:** interface AppKit adaptada a aparência clara e escura, barra lateral em três estados (expandida, trilho compacto `⌥⌘S` e oculta `⌃⌘S`), quadros da Grade redesenhados com anel de seleção e foco rápido (`⤢`), e leitura de memória física (RAM) por aba e total medido do aplicativo.
- **Estabilidade:** corrigido fechamento inesperado ao selecionar ou encerrar sessões diretamente pela barra lateral.

---

## Requisitos mínimos

- **Mac com Apple Silicon (`arm64`):** chips M1, M2, M3, M4 ou superior. *(Macs Intel `x86_64` não são suportados.)*
- **macOS 14.0 (Sonoma) ou superior.**
- **Navegador padrão** configurado no macOS para a ativação inicial da conta do hub e para links externos do TopIdle/lives.

---

## Como instalar o `.dmg`

1. Baixe os dois arquivos desta release:
   - `Idle-Hub-<versão>-macos-arm64.dmg`
   - `Idle-Hub-<versão>-macos-arm64.dmg.sha256`
2. *(Opcional, recomendado)* Verifique a integridade do arquivo no Terminal:
   ```sh
   shasum -a 256 -c Idle-Hub-<versão>-macos-arm64.dmg.sha256
   ```
   A saída esperada termina em `: OK`.
3. Abra o arquivo `.dmg` com duplo clique.
4. Arraste **`Idle Hub.app`** para o atalho **`Applications`** dentro da janela do instalador.
5. Ejete o volume `Idle Hub` e abra o **Idle Hub** pela pasta `Aplicativos` ou pelo Spotlight.

> [!NOTE]
> Este projeto é **open source** e, quando publicado sem certificado pago Apple Developer ID / notarização, o `.dmg` é distribuído com assinatura local *ad-hoc* e **Hardened Runtime**. Na primeira abertura no macOS, caso o Gatekeeper exiba aviso de desenvolvedor não identificado:
> - Clique em **OK**, abra **Ajustes do Sistema → Privacidade e Segurança** e clique em **Abrir Mesmo Assim**; **ou**
> - Execute no Terminal após copiar para `Aplicativos`:
>   ```sh
>   xattr -cr "/Applications/Idle Hub.app"
>   ```

---

## Atualizando a partir da `v0.1.0`

A versão `0.2.0` preserva o mesmo **`CFBundleIdentifier` (`com.idlehub.macos`)**, o mesmo diretório de estado (**`~/Library/Application Support/IdleHub/idle-hub.sqlite3`**), os mesmos identificadores de serviço nas Chaves do macOS (`com.idlehub.macos.device-link` e `com.idlehub.macos.game-login`) e os mesmos perfis isolados do WebKit (`WKWebsiteDataStore` por UUID).

Para atualizar mantendo grupos, contas, histórico e saves locais:

1. Encerre o Idle Hub em execução com **`⌘Q`** (ou pelo menu da barra de menus → **Sair do Idle Hub**).
2. Abra o novo `Idle-Hub-0.2.0-macos-arm64.dmg` e arraste **`Idle Hub.app`** para **`Applications`**, escolhendo **Substituir**.
3. Reabra o **Idle Hub**. O banco SQLite local é atualizado automaticamente de forma aditiva (`user_version` 2 → 3, criando a tabela `catalog_snapshot`) preservando todas as contas e sessões salvas.
4. *(Observação em builds open-source ad-hoc)* Como a assinatura *ad-hoc* muda entre compilações, o macOS pode pedir novamente autorização do Gatekeeper na primeira abertura e confirmação de acesso ao item existente nas Chaves do macOS.

---

## Ativação no primeiro uso

1. Ao iniciar o **Idle Hub** pela primeira vez, a tela de ativação mostra o endereço do servidor do hub e o nome sugerido para este Mac.
2. Clique em **Vincular este Mac**. O aplicativo abre automaticamente o seu navegador padrão na página do Idle Hub.
3. Faça login ou crie uma conta com e-mail e senha:
   - O serviço do hub **não envia e-mails**. Ao criar a conta, guarde em local seguro o **código de recuperação de uso único** apresentado uma única vez.
4. Aprove o vínculo do Mac no navegador. O retorno automático conclui a ativação e salva a credencial de dispositivo nas **Chaves do macOS (Keychain)**.
5. **Permissão de notificações:** o macOS pode solicitar permissão para alertas do Idle Hub — autorize para receber avisos quando uma conta desconectar após esgotar tentativas ou precisar de novo login.
6. **Funcionamento local contínuo:** após vinculado, o Idle Hub continua funcionando normalmente mesmo que o servidor do hub fique temporariamente indisponível. Você pode consultar ou revogar seus Macs vinculados a qualquer momento na página `/conta` do hub.

---

## Como usar e atalhos de teclado

- Abra o **Catálogo de jogos** (`⌘K`) para consultar jogos curados e adicionar contas, ou clique em **`+`** (`⌘T`) para abrir qualquer URL **`https://`** de jogo.
- Cada aba recebe um perfil isolado do WebKit (`WKWebsiteDataStore`) — cookies, `localStorage` e `IndexedDB` nunca se misturam entre contas, mesmo quando duas ou mais abas abrem exatamente o mesmo jogo.
- O limite é de **até 4 sessões simultâneas por jogo** (independente entre jogos diferentes).

| Atalho | Ação |
| --- | --- |
| `⌘T` | Abrir painel **Nova aba** |
| `⌘K` | Abrir ou fechar o **Catálogo de jogos** |
| `⌘⇧L` | Abrir o **Cofre de login** da conta selecionada |
| `⌘⌥L` | Abrir ou fechar o **painel lateral** (lives da Twitch / Kick e páginas do TopIdle) |
| `⌘G` | Alternar entre visão em **Foco** e **Grade** (sem recarregar sessões) |
| `⌘⌥1` / `⌘⌥2` | Ir diretamente para **Foco** ou **Grade** |
| `⌃⌘S` | Mostrar ou ocultar a barra lateral |
| `⌥⌘S` | Alternar a barra lateral entre **expandida** e **trilho compacto** |
| `⌘1` a `⌘4` | Selecionar rapidamente as sessões ativas 1 a 4 do grupo atual |
| `⌘[` / `⌘]` | Navegar para a sessão anterior / próxima |
| `⌘Y` | Abrir ou fechar o **Histórico de sessões** |
| `Esc` | Fechar o painel aberto (Nova aba, Histórico, Catálogo ou Cofre); com o foco nos controles do painel lateral, fecha a janela de login aberta nele ou o próprio painel |
| `⌘W` | Fechar a janela mantendo o hub e as sessões ativos na **barra de menus** |
| `⌘⇧W` | Encerrar a sessão da conta selecionada (mantendo o perfil salvo para reabrir depois) |
| `⌘M` | Minimizar a janela mantendo as sessões ativas em segundo plano |
| `⌘Q` | **Sair do Idle Hub** e encerrar todas as sessões em execução |

---

## Jogos testados e compatibilidade conhecida

O Idle Hub aceita **qualquer URL HTTPS**. Abaixo estão os jogos do catálogo curado e as observações técnicas conhecidas das validações (`#260`, `#261`, `#262`, `#263`, `#267`, `#268`):

### Jogos no catálogo

| Jogo | URL oficial | Status no catálogo | Detalhes observados |
| --- | --- | --- | --- |
| **Evolve Idle** | `https://pmotschmann.github.io/Evolve/` | **Compatível (4/4 sessões simultâneas)** | 4 saves totalmente independentes em `localStorage`, progressão contínua em segundo plano na barra de menus (Web Worker), restauração integral após reinício. Consumo medido com 4 contas sem janela: ~`9,3%` de 1 núcleo CPU, ~`603 MiB` RAM total e Energy Impact `11,4` (Apple M4, macOS 26.6). |
| **Trimps** | `https://trimps.github.io/` | **Compatível (4/4 sessões simultâneas)** | Isolamento total entre 4 perfis, coexistência simultânea com 4 sessões de Evolve Idle, visão em grade 2×2 e restauração limpa após fechar/reabrir o app. |
| **Foliary** | `https://foliary.com.br/` | **Não testado** (vínculo TopIdle verificado) | Jogo de navegador listado no ranking mensal do TopIdle (ficha verificada `foliary-a-colonia-ganha-vida-ba190b`). Oferece **Votar no TopIdle** no catálogo; ainda pendente de validação completa de 4 sessões e segundo plano no Mac. |
| **Outros jogos HTTPS** | Qualquer `https://...` | Suportado | Jogos com anti-bot/CAPTCHA rigoroso ou dependentes exclusivamente de `requestAnimationFrame` podem exigir interação manual ou reduzir cadência em segundo plano. |

### Compatibilidade conhecida e limitações

- **Somente URLs `https://` são aceitas para jogos:** endereços `http://`, `file://`, `ftp://`, `javascript:` e URLs com usuário/senha embutidos (`https://user:pass@...`) são bloqueados por segurança (`#261`).
- **Jogos com login próprio e expiração de sessão:** cada jogo mantém seu próprio fluxo de autenticação dentro da respectiva aba isolada. Se o servidor do jogo responder `HTTP 401`, redirecionar para uma rota de login (`/login`, `/signin`, `/auth/...`) ou exibir aviso de sessão expirada, o Idle Hub interrompe recarregamentos automáticos, marca a conta como **Login necessário** e envia notificação nativa pelo macOS (`#263`).
- **Sistemas anti-bot, CAPTCHA e verificações de navegador:** jogos protegidos por desafios anti-bot rígidos (como Cloudflare Turnstile ou CAPTCHA interativo) podem exigir intervenção manual na aba do jogo ao iniciar ou renovar a sessão (`#260`). O Idle Hub usa o motor WebKit nativo do sistema (Safari/macOS) e não contorna desafios anti-bot.
- **Jogos baseados exclusivamente em `requestAnimationFrame` (`rAF`):** para economizar bateria e CPU, o Idle Hub oculta explicitamente as `WKWebView`s quando a janela é minimizada ou fechada para a barra de menus — o que reduz o consumo de CPU/energia em até ~88–91% (`#260`). Jogos que avançam lógica em **Web Worker**, **WebSocket** ou **`setInterval`** seguem progredindo normalmente em segundo plano; jogos cujo loop de progresso dependa exclusivamente de `requestAnimationFrame` (60 fps visível) podem pausar ou desacelerar enquanto fora de tela.
- **Suspensão do Mac (sleep):** o Idle Hub evita App Nap enquanto há pelo menos uma sessão ativa, mas **não bloqueia** a suspensão ociosa normal do Mac. Quando o Mac acorda da suspensão, todas as sessões ativas são reavaliadas automaticamente (recuperando quedas e alertando sessões expiradas sem recarregar sessões saudáveis — `#263`).
- **Privacidade dos dados dos jogos e do cofre:** cookies, saves e dados de navegação dos jogos ficam exclusivamente no seu Mac, gerenciados pelo WebKit por perfil. O banco SQLite local guarda apenas metadados do hub, a última versão do catálogo e o histórico de eventos de conexão, sem cookies nem senhas (`#261`, `#263`, `#267`, `#269`). Credenciais salvas no cofre ficam somente nas Chaves locais do macOS (fora do iCloud).
- **Catálogo remoto e modo offline:** o catálogo depende do endpoint `GET /api/v1/catalog` publicado no servidor do hub. Enquanto o servidor estiver indisponível ou sem o endpoint, o app exibe a última versão salva localmente (ou aviso discreto caso nunca tenha sido baixado) mantendo **Ranking mensal do TopIdle** e abertura manual (`⌘T`) totalmente operacionais.
- **Regras multi-conta:** o hub impõe o limite técnico de até 4 sessões simultâneas por jogo, mas cabe ao jogador respeitar os termos de uso de cada jogo quanto ao uso de múltiplas contas.
