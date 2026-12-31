# Idle Hub para macOS — Notas da Release (`.dmg`)

Versão gratuita do **Idle Hub** para macOS (cumulativa pós-MVP): um hub nativo (AppKit + WebKit) para organizar múltiplas contas independentes de jogos idle de navegador, mantê-las ativas em segundo plano na barra de menus, acompanhar lives ao lado dos jogos e avisar pelo macOS quando uma conta exigir atenção.

---

## Novidades desta versão (`0.4.0`)

- **Redesign completo do Idle Hub (AppKit + WebKit):**
  - **6 temas sincronizados × Claro/Escuro + Alto Contraste** (*Obsidiana*, *Esmeralda*, *Âmbar*, *GBA Clássico*, *Pokébola Arcade* e *Fliperama Neon*) com contraste WCAG AA verificado em testes automatizados nos 12 modos;
  - **Seletor de temas 2×3 com miniaturas ao vivo** em Ajustes (`⌘,`), mostrando prévia da barra lateral, barra superior, cards, cantos e acento de cada tema;
  - **Shell macOS refinado:** atalhos `⌘1`–`⌘4` com keycaps hairline estilo Raycast na barra lateral e na Grade, controle segmentado Foco/Grade limpo, botões com feedback tátil, ícones SF Symbols consistentes (incluindo janelas pop-out `⧉`) e cantos pixelados nos temas Arcade.
- **Central pokeAFK (`⌘⇧K`) e Motor v2.6.5 calibrado:**
  - Simulador de **Hunts**, **Calculadora** (PvP / Farm / Coringa + Comparar A × B), **Farm XP & Analisador**, **Radar de Mercado**, **Bolsa multi-conta**, **Lives parceiras**, **Histórico com gráfico de XP**, **Guia / Tier List / Matriz de 19 tipos** e **Diagnóstico**;
  - Correções no motor de cálculo pokeAFK usando dados reais (`real_data.json`), abates/h de golpes em área por bando, XP efetivo vs medido e Tier List filtrada para espécies realmente lançadas;
  - Nova UI 100% tokenizada (zero cores hardcoded), barras de progresso com marcas de limiar `25% / 50% / 75%`, badges semânticas de risco (`Seguro`, `Perigo`, `Alto risco`) e modo painel lateral responsivo.
- **Monitor de caçadas (`⌥⌘M`) redesenhado como HUD flutuante:**
  - Sincronizado com todos os 6 temas do app, faixa KPI 4 colunas (`Ativas`, `XP/h`, `Abates/h`, `Ações`), cartões por conta com barra de XP com marcas de limiar e botões de ação prioritária (`Votar agora`, `Sem poções`, `Focar conta`).
- **Extensões por conta (`WKWebExtension`, macOS 15.4+):**
  - Suporte nativo para aprovar e isolar pastas de extensão por perfil de conta direto no menu da barra lateral, com revisão de permissões e isolamento completo entre contas.

### Recursos que já vinham da `0.3.0` e `0.2.0`

- **TopIdle ao lado do jogo:** **Votar no TopIdle** (nas fichas com vínculo verificado, como **Foliary**) e **Ranking mensal do TopIdle** agora abrem no painel lateral, sem sair do Idle Hub e sem recarregar as contas abertas. O link leva só o identificador do jogo, nunca dados da sua conta, do perfil ou do Mac.
- **Página completa do canal das lives:** no painel lateral (`⌘⌥L`), cole o link de um canal da Twitch ou da Kick e clique em **Abrir canal** (ou tecle Return) para ver a página oficial do canal, com chat. **Assistir** continua carregando só o player. Nada toca antes de um desses cliques.
- **Login do painel guardado:** o painel lateral passa a ter um perfil web próprio e persistente. Entre uma vez no TopIdle (Discord ou Google), na Twitch ou na Kick (inclusive com Google ou Apple) e o login continua lá nas próximas aberturas do app.
- **Painel lateral redimensionável:** arraste a divisória entre o jogo e o painel (de 340 a 960 pt; o jogo nunca fica com menos de 360 pt). O padrão é 920 pt, largura em que a Twitch mostra vídeo e chat lado a lado, e o Idle Hub lembra a largura escolhida. Pelo teclado: leve o foco à divisória com Tab; ← alarga e → estreita o painel (16 pt por toque, 64 pt com Option). Redimensionar não recarrega o jogo nem a página do painel.
- **Métricas na barra lateral:** cada conta ativa mostra, embaixo do nome, há quanto tempo a sessão está aberta e, à direita, a memória (RAM) que ela usa. O rodapé **Memória do Idle Hub** mostra o total do app. No trilho compacto, os mesmos números aparecem na dica e para o VoiceOver.
- **Visual renovado:** barra lateral, barra superior, Grade, Catálogo, Nova aba, Cofre, Histórico, tela de vínculo, painel lateral e avisos seguem um só conjunto de cores, espaçamentos e tipos, nos temas claro e escuro, com contraste conferido. Corrigido o realce que aparecia em todos os botões ao mesmo tempo ao passar o mouse.

### O painel lateral em detalhe

- **Perfil isolado dos jogos:** o login do painel fica num perfil web só dele, criado na primeira abertura da `0.3.0`. Ele não se mistura com nenhuma conta de jogo (cookies e dados de site continuam separados) e não é apagado quando você remove uma conta. Para sair do TopIdle, da Twitch ou da Kick, use o "sair" do próprio site dentro do painel.
- **O que abre no painel:** a votação e o ranking do TopIdle, a página do canal e o player da Twitch e da Kick, e as janelas de login desses sites: `discord.com` e `accounts.google.com` no TopIdle; `accounts.google.com` e `appleid.apple.com` na Kick (a Twitch faz o login no próprio `twitch.tv`). As janelas de login abrem por cima da página.
- **O que vai para o navegador padrão:** qualquer outro link clicado dentro do painel; o botão **Abrir no navegador**; e o canal quando a página não carrega no painel ou tem restrição de idade.
- **⌘+clique:** em **Votar no TopIdle**, **Ranking mensal do TopIdle**, **Abrir canal** ou **Assistir**, abre o mesmo link no navegador padrão em vez do painel. O login do navegador e o do painel são independentes.
- **Teclado:** `⌘⌥L` abre ou fecha o painel; com o foco nos controles do painel, `Esc` fecha a janela de login aberta nele ou o próprio painel.

### Recursos que já vinham da `0.2.0`

- **Catálogo curado de jogos (`⌘K`):** consulta `GET /api/v1/catalog` no serviço do hub com revalidação por `ETag`/`304`, mantém cache local em SQLite para consulta offline (com aviso discreto), exibe status e observações de compatibilidade testada e permite **Adicionar conta** respeitando o limite de 4 sessões simultâneas por jogo.
- **Cofre local de logins nas Chaves do macOS (`⌘⇧L`):** salva usuário, senha e nota por conta de jogo exclusivamente no Keychain de login local (`com.idlehub.macos.game-login`, fora do iCloud e fora do SQLite), exige Touch ID ou senha do Mac (`LAContext`) para revelar ou copiar a senha, marca a cópia como oculta e limpa a área de transferência após 60 s, sem autopreenchimento na WebView.
- **Redesign de Foco e Grade e consumo de memória por aba:** interface AppKit adaptada a aparência clara e escura, barra lateral em três estados (expandida, trilho compacto `⌥⌘S` e oculta `⌃⌘S`), quadros da Grade com anel de seleção e foco rápido (`⤢`), e leitura de memória física (RAM) por aba e total medido do aplicativo.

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

## Atualizando a partir da `v0.3.0` (ou `v0.2.0`)

A versão `0.4.0` mantém o mesmo **`CFBundleIdentifier` (`com.idlehub.macos`)**, o mesmo diretório de estado (**`~/Library/Application Support/IdleHub/idle-hub.sqlite3`**), os mesmos serviços nas Chaves do macOS (`com.idlehub.macos.device-link` e `com.idlehub.macos.game-login`) e os mesmos perfis isolados do WebKit de cada conta (`WKWebsiteDataStore` por UUID). As novas tabelas e colunas são aplicadas automaticamente por migrações aditivas do SQLite, sem perder grupos, contas, saves, histórico nem logins do cofre.

Para atualizar mantendo todos os seus dados:

1. Encerre o Idle Hub em execução com **`⌘Q`** (ou pelo menu da barra de menus → **Sair do Idle Hub**).
2. Abra o novo `Idle-Hub-0.4.0-macos-arm64.dmg` e arraste **`Idle Hub.app`** para **`Applications`**, escolhendo **Substituir**.
3. Reabra o **Idle Hub**. Suas contas reabrem com os mesmos perfis e saves.
4. *(Builds open-source com assinatura ad-hoc)* Como a assinatura *ad-hoc* muda a cada compilação, o macOS pode pedir de novo a autorização do Gatekeeper na primeira abertura (**Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim**, ou `xattr -cr "/Applications/Idle Hub.app"`) e pedir confirmação para o app acessar os itens que ele já tinha nas Chaves do macOS. Escolha **Permitir sempre** para não ver o pedido de novo.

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
| `←` / `→` (na divisória do painel lateral) | `←` alarga e `→` estreita o painel lateral em 16 pt (com `⌥`, 64 pt); a divisória recebe o foco com `Tab` |
| `⌘`+clique | Em **Votar no TopIdle**, **Ranking mensal do TopIdle**, **Abrir canal** ou **Assistir**, abre o link no navegador padrão em vez do painel lateral |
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
