# Idle Hub para macOS — Release do MVP (`.dmg`)

Primeira versão gratuita do **Idle Hub** para macOS: um hub nativo (AppKit + WebKit) para organizar múltiplas contas independentes de jogos idle de navegador, mantê-las ativas em segundo plano na barra de menus e avisar pelo macOS quando uma conta exigir atenção.

---

## Requisitos mínimos

- **Mac com Apple Silicon (`arm64`):** chips M1, M2, M3, M4 ou superior. *(Macs Intel `x86_64` não são suportados.)*
- **macOS 14.0 (Sonoma) ou superior.**
- **Navegador padrão** configurado no macOS para a ativação inicial da conta do hub.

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
> Este projeto é **open source** e o `.dmg` é distribuído com assinatura local *ad-hoc* e **Hardened Runtime** (sem certificado pago Apple Developer ID / notarização). Na primeira abertura no macOS, caso o Gatekeeper exiba aviso de desenvolvedor não identificado:
> - Clique em **OK**, abra **Ajustes do Sistema → Privacidade e Segurança** e clique em **Abrir Mesmo Assim**; **ou**
> - Execute no Terminal após copiar para `Aplicativos`:
>   ```sh
>   xattr -cr "/Applications/Idle Hub.app"
>   ```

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

- Clique em **`+`** (ou pressione **`⌘T`**) e informe qualquer URL **`https://`** de jogo.
- Cada aba recebe um perfil isolado do WebKit (`WKWebsiteDataStore`) — cookies, `localStorage` e `IndexedDB` nunca se misturam entre contas, mesmo quando duas ou mais abas abrem exatamente o mesmo jogo.
- O limite é de **até 4 sessões simultâneas por jogo** (independente entre jogos diferentes).

| Atalho | Ação |
| --- | --- |
| `⌘T` | Abrir painel **Nova aba** |
| `⌘G` | Alternar entre visão em **Foco** e **Grade** (sem recarregar sessões) |
| `⌘⌥1` / `⌘⌥2` | Ir diretamente para **Foco** ou **Grade** |
| `⌘1` a `⌘4` | Selecionar rapidamente as sessões ativas 1 a 4 |
| `⌘[` / `⌘]` | Navegar para a sessão anterior / próxima |
| `⌘Y` | Abrir ou fechar o **Histórico de sessões** |
| `Esc` | Fechar o painel aberto (Nova aba ou Histórico) |
| `⌘W` | Fechar a janela mantendo o hub e as sessões ativos na **barra de menus** |
| `⌘⇧W` | Encerrar a sessão da conta selecionada (mantendo o perfil salvo para reabrir depois) |
| `⌘M` | Minimizar a janela mantendo as sessões ativas em segundo plano |
| `⌘Q` | **Sair do Idle Hub** e encerrar todas as sessões em execução |

---

## Jogos testados e compatibilidade conhecida

O Idle Hub aceita **qualquer URL HTTPS**. Abaixo estão os jogos validados em Apple Silicon nesta versão e as observações técnicas conhecidas das validações do MVP (`#260`, `#261`, `#262`, `#263`):

### Jogos validados

| Jogo | URL testada | Resultado | Detalhes observados |
| --- | --- | --- | --- |
| **Evolve Idle** | `https://pmotschmann.github.io/Evolve/` | **Compatível (4/4 sessões simultâneas)** | 4 saves totalmente independentes em `localStorage`, progressão contínua em segundo plano na barra de menus (Web Worker), restauração integral após reinício. Consumo medido com 4 contas sem janela: ~`9,3%` de 1 núcleo CPU, ~`603 MiB` RAM total e Energy Impact `11,4` (Apple M4, macOS 26.6). |
| **Trimps** | `https://trimps.github.io/` | **Compatível (4/4 sessões simultâneas)** | Isolamento total entre 4 perfis, coexistência simultânea com 4 sessões de Evolve Idle, visão em grade 2×2 e restauração limpa após fechar/reabrir o app. |

### Compatibilidade conhecida e limitações

- **Somente URLs `https://` são aceitas para jogos:** endereços `http://`, `file://`, `ftp://`, `javascript:` e URLs com usuário/senha embutidos (`https://user:pass@...`) são bloqueados por segurança (`#261`).
- **Jogos com login próprio e expiração de sessão:** cada jogo mantém seu próprio fluxo de autenticação dentro da respectiva aba isolada. Se o servidor do jogo responder `HTTP 401`, redirecionar para uma rota de login (`/login`, `/signin`, `/auth/...`) ou exibir aviso de sessão expirada, o Idle Hub interrompe recarregamentos automáticos, marca a conta como **Login necessário** e envia notificação nativa pelo macOS (`#263`).
- **Sistemas anti-bot, CAPTCHA e verificações de navegador:** jogos protegidos por desafios anti-bot rígidos (como Cloudflare Turnstile ou CAPTCHA interativo) podem exigir intervenção manual na aba do jogo ao iniciar ou renovar a sessão (`#260`). O Idle Hub usa o motor WebKit nativo do sistema (Safari/macOS) e não contorna desafios anti-bot.
- **Jogos baseados exclusivamente em `requestAnimationFrame` (`rAF`):** para economizar bateria e CPU, o Idle Hub oculta explicitamente as `WKWebView`s quando a janela é minimizada ou fechada para a barra de menus — o que reduz o consumo de CPU/energia em até ~88–91% (`#260`). Jogos que avançam lógica em **Web Worker**, **WebSocket** ou **`setInterval`** seguem progredindo normalmente em segundo plano; jogos cujo loop de progresso dependa exclusivamente de `requestAnimationFrame` (60 fps visível) podem pausar ou desacelerar enquanto fora de tela.
- **Suspensão do Mac (sleep):** o Idle Hub evita App Nap enquanto há pelo menos uma sessão ativa, mas **não bloqueia** a suspensão ociosa normal do Mac. Quando o Mac acorda da suspensão, todas as sessões ativas são reavaliadas automaticamente (recuperando quedas e alertando sessões expiradas sem recarregar sessões saudáveis — `#263`).
- **Privacidade dos dados dos jogos:** cookies, saves e dados de navegação dos jogos ficam exclusivamente no seu Mac, gerenciados pelo WebKit por perfil. O banco SQLite local guarda apenas metadados do hub e histórico de eventos de conexão, sem cookies nem tokens de query (`#261`, `#263`).
- **Regras multi-conta:** o hub impõe o limite técnico de até 4 sessões simultâneas por jogo, mas cabe ao jogador respeitar os termos de uso de cada jogo quanto ao uso de múltiplas contas.

---

## Fora do escopo deste primeiro `.dmg` (planejado para versões seguintes)

- Catálogo curado de jogos e links de votação no TopIdle;
- Cofre local de logins nas Chaves do macOS;
- Painel lateral de lives da Twitch e da Kick.
