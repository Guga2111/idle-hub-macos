# Idle Hub para macOS — desenho da primeira versão

**Estado** — Aprovado em 13/12/2026 pelo responsável pelo produto nesta conversa.

**Revisão de escopo** — Twitch, Kick, catálogo, links de votação do TopIdle e cofre de logins entram em versões posteriores à publicação do primeiro `.dmg`.

**Planejamento** — [Projeto Idle Hub para macOS no Oriens](https://oriens.luisgosampaio.com/tasks/project/5).

## Objetivo

Oferecer um hub gratuito para jogos idle de navegador em Macs com Apple Silicon e macOS 14 ou superior. A primeira versão reúne contas independentes do mesmo jogo, mantém as sessões ativas em segundo plano e avisa quando uma conta precisa de atenção. A referência funcional é o [IdleDeck](https://idledeck.com.br/). A interface terá identidade própria e seguirá as convenções do macOS.

## Experiência

- No primeiro uso, o app abre o navegador padrão para cadastro ou login com e-mail e senha e vincula o Mac. Depois da ativação, o funcionamento local continua durante indisponibilidades do serviço do hub. Cada jogo mantém seu próprio fluxo de login.
- O botão **+** abre uma nova aba com um campo para a URL HTTPS do jogo. Depois de carregar, a área principal exibe somente o jogo. A sidebar agrupa abas por jogo e identifica cada conta. Cada aba usa um perfil independente, inclusive quando duas abas apontam para a mesma URL.
- O hub permite até quatro sessões simultâneas por jogo. Ao atingir o limite, informa ao usuário que precisa encerrar uma sessão antes de abrir outra naquele grupo. Os perfis persistem entre execuções, sujeitos à validade de sessão definida pelo jogo.
- A conta selecionada preenche a área principal por padrão. Uma visão em grade exibe as contas lado a lado. Alternar entre foco e grade preserva as sessões.
- Fechar a janela mantém o hub na barra de menus e as sessões ativas enquanto o Mac estiver acordado. **Sair** ou `⌘Q` encerra as sessões em execução. Ao acordar da suspensão, o app reavalia as sessões ativas.
- Falhas detectáveis geram tentativas automáticas e espaçadas de recarregar a página no mesmo perfil. O histórico local registra quedas e recuperações. Quando as tentativas se esgotam ou o app detecta que é preciso entrar novamente, ele avisa pelo macOS.
- O usuário pode informar qualquer URL HTTPS. A documentação do lançamento lista os jogos testados no Mac e os resultados de compatibilidade.

## Arquitetura do MVP

| Área | Responsabilidade |
| --- | --- |
| `app/` | Rust com AppKit e WebKit do sistema. Gerencia a sidebar, a grade, as WebViews, o ciclo de vida das sessões e as notificações. SQLite guarda configurações e histórico. O WebKit guarda os dados de navegação por perfil. As Chaves do macOS guardam a credencial de vínculo. |
| `server/` | Um serviço Rust com Axum e PostgreSQL, incluindo as páginas web de cadastro, login e recuperação. Gerencia credenciais do hub, sessões web, vínculo e revogação de dispositivos. |
| `docs/` | Desenho, decisões técnicas e procedimentos de execução e validação em Markdown e PT-BR. O catálogo da software house recebe o vínculo com o Oriens e o endereço do repositório na inicialização do projeto. |

O app atribui um identificador persistente a cada conta e usa esse identificador para selecionar o [perfil de dados do WebKit](https://developer.apple.com/documentation/webkit/wkwebsitedatastore/init%28foridentifier%3A%29). As páginas dos jogos rodam em WebViews separadas da interface do produto e sem acesso aos comandos internos do hub. URLs informadas pelo usuário, cookies, histórico e preferências dos jogos ficam no Mac.

O servidor trata o e-mail como identificador sem confirmação de posse. O cadastro entrega um código de recuperação de uso único para o usuário guardar. A recuperação emite um novo código. O serviço usa hash para senhas e códigos, limita tentativas de autenticação e recuperação e não envia e-mails. Se o usuário perder a senha e o código, não haverá recuperação pelo e-mail. O vínculo com o Mac usa autorização de curta duração e de uso único, associada à ativação iniciada no app. [Diretrizes de autenticação e recuperação do NIST](https://pages.nist.gov/800-63-4/sp800-63b.html)

AppKit foi escolhido para controlar diretamente o layout, o ciclo de vida das WebViews e a barra de menus. Tauri foi avaliado como alternativa, mas sua [API de múltiplas WebViews](https://docs.rs/tauri/latest/src/tauri/window/mod.rs.html#1173) exige a opção `unstable`. [CEF](https://github.com/tauri-apps/cef-rs) fica como alternativa a reavaliar se o WebKit falhar com jogos prioritários, pois incorpora um motor que o projeto passa a distribuir e atualizar.

## MVP — primeiro `.dmg`

1. **Validar o WebKit no Mac.** Usar uma página de teste controlada para abrir quatro sessões independentes na mesma origem. Confirmar que cookies e armazenamento permanecem separados após alternar vistas e reiniciar. Medir CPU, memória do app e dos processos WebKit associados e impacto energético com 0, 1 e 4 sessões. Comparar janela em foco, minimizada e fechada com o app na barra de menus. Testar com pelo menos um jogo compatível com o uso multi-conta antes do lançamento. O primeiro jogo e a meta numérica de consumo ainda serão definidos a partir da validação. [Comportamento do WebKit em segundo plano](https://webkit.org/blog/8970/how-web-content-can-affect-power-usage/)
2. **Entregar o fluxo local.** Implementar criação de abas, agrupamento por jogo, limite simultâneo, persistência, foco, grade e barra de menus. Verificar a restauração dos perfis, a navegação por teclado e os estados de abertura e encerramento das sessões.
3. **Validar recuperação e histórico.** Reproduzir interrupções com a página de teste. Confirmar que a recuperação reutiliza o perfil, que as tentativas terminam ou são canceladas quando a sessão é encerrada, e que histórico e alertas refletem o resultado. Exercitar suspensão e retomada no Mac.
4. **Integrar conta do hub e ativação.** Implementar cadastro, login, recuperação e vínculo no navegador padrão. Testar reutilização de código rejeitada, vínculo revogado, tentativas concorrentes e continuidade local durante indisponibilidade do serviço após o vínculo.
5. **Configurar o deploy manual do servidor na VPS.** Publicar o Axum e o PostgreSQL por um workflow acionado manualmente no GitHub Actions, restrito ao código já integrado à `main`. Identificar a versão pelo SHA, validar serviço e vínculo por HTTPS e documentar o procedimento de backup e rollback. [Oriens #271](https://oriens.luisgosampaio.com/tasks?task=271)
6. **Preparar e publicar a versão gratuita.** Automatizar formatação, Clippy, testes e build no macOS. Validar a instalação do `.dmg` em um Mac limpo e a ativação com o servidor publicado na VPS. Publicar no GitHub Releases com instruções e compatibilidade conhecida. A proposta aprovada inclui assinatura Developer ID e notarização antes da distribuição pública. [GitHub Releases](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository) · [Notarização da Apple](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/)

## Versões pós-MVP

A publicação do primeiro `.dmg` no GitHub Releases precede estas entregas. A ordem abaixo é proposta. Cada versão tem sua própria validação e um `.dmg` atualizado no GitHub Releases.

### Catálogo e votação no TopIdle

O hub mostra uma lista curada com nome do jogo, categoria, URL oficial e resultado dos testes de compatibilidade. **Adicionar conta** segue o fluxo normal e respeita o limite por jogo. O serviço do hub publica o catálogo público e o app preserva a última versão disponível para consulta local. As fichas com vínculo ao TopIdle oferecem **Votar no TopIdle**, que abre o link oficial no navegador padrão. O link identifica o jogo e o usuário confirma o voto no próprio TopIdle. O catálogo inclui acesso ao ranking mensal completo. [Ranking do TopIdle](https://topidle.com/jogos-idle-lancados) · [Integração do TopIdle](https://topidle.com/integracao.html)

**Aceite** — Abrir uma conta pelo catálogo, conferir o limite por jogo, abrir a votação do jogo correto e consultar a última lista disponível durante indisponibilidade do serviço.

### Cofre de logins

O usuário pode salvar, consultar, editar e excluir manualmente credenciais associadas às contas de jogo. As credenciais ficam no Mac, em itens locais das Chaves do macOS. A interface nativa exige autenticação local para revelar ou copiar uma senha. O usuário insere os dados diretamente no formulário do jogo. [Proteção de itens nas Chaves do macOS](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility)

**Aceite** — Validar o ciclo do cofre com dados de teste, confirmar a autenticação local e verificar a ausência dos segredos no SQLite, nos logs e no tráfego do hub.

### Lives da Twitch e da Kick

O usuário abre o canal por link em um painel do hub que pode ficar ao lado do jogo. A reprodução começa por ação do usuário. O painel usa uma sessão separada dos jogos, carrega as páginas ou os players oficiais e oferece abertura no navegador padrão quando a reprodução interna estiver indisponível. [Twitch](https://dev.twitch.tv/docs/embed/video-and-clips/) · [Kick](https://help.kick.com/pt-BR/articles/8010826-como-fazer-embed-da-sua-livestream-da-kick)

**Aceite** — Reproduzir uma live pública de cada serviço enquanto uma sessão de jogo permanece ativa. Verificar a alternativa de abertura externa e medir CPU, memória e energia com o painel aberto e após fechá-lo.

Sincronização, abas auxiliares para wiki e mercado, extensões, gamificação, canais externos de alerta e cobrança são possibilidades para versões futuras.
