# Idle Hub para macOS — desenho da primeira versão

**Estado** — Aprovado em 13/12/2026 pelo responsável pelo produto nesta conversa.

**Revisão de escopo** — Twitch, Kick, catálogo, links de votação do TopIdle e cofre de logins incluídos na primeira versão por solicitação do responsável pelo produto.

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

## Lives, catálogo e cofre

- **Lives.** O usuário abre um canal da Twitch ou da Kick pelo link em um painel do hub, ao lado do jogo quando desejar. A reprodução começa por ação do usuário. O painel usa uma sessão separada das contas dos jogos e oferece abertura no navegador padrão quando a reprodução interna não estiver disponível. A integração usa as páginas ou os players oficiais dos serviços. [Twitch](https://dev.twitch.tv/docs/embed/video-and-clips/) · [Kick](https://help.kick.com/pt-BR/articles/8010826-como-fazer-embed-da-sua-livestream-da-kick)
- **Catálogo.** O hub mostra uma lista inicial curada de jogos, com nome, categoria, URL oficial e informação de compatibilidade testada no Mac. **Adicionar conta** segue o fluxo normal e respeita o limite por jogo. A lista é publicada pelo serviço do hub e o app mantém uma cópia da última versão obtida para consulta local.
- **TopIdle.** A ficha de um jogo associado ao TopIdle oferece **Votar no TopIdle**, que abre no navegador padrão o link oficial de votação daquele jogo. O link identifica somente o jogo. O usuário entra e confirma seu voto no próprio TopIdle. O catálogo também oferece acesso ao ranking mensal completo. A API pública documentada fornece posição e votos por jogo identificado. O catálogo inicial funciona com fichas curadas e links oficiais. [Ranking do TopIdle](https://topidle.com/jogos-idle-lancados) · [Integração e API do TopIdle](https://topidle.com/integracao.html)
- **Cofre.** O usuário pode salvar, consultar, editar e excluir manualmente credenciais associadas a cada conta de jogo cadastrada no hub. As senhas ficam em itens locais das Chaves do macOS. A interface nativa exige autenticação local para exibir ou copiar uma senha. O usuário insere as credenciais no formulário do jogo. [Proteção de itens nas Chaves do macOS](https://developer.apple.com/documentation/security/restricting-keychain-item-accessibility)

## Arquitetura

| Área | Responsabilidade |
| --- | --- |
| `app/` | Rust com AppKit e WebKit do sistema. Gerencia a sidebar, a grade, as WebViews, o ciclo de vida das sessões, as notificações, o painel de lives, o catálogo e o cofre local. SQLite guarda configurações e histórico. O WebKit guarda os dados de navegação por perfil. As Chaves do macOS guardam a credencial de vínculo e os logins do cofre. |
| `server/` | Um serviço Rust com Axum e PostgreSQL, incluindo as páginas web de cadastro, login e recuperação. Gerencia credenciais do hub, sessões web, vínculo e revogação de dispositivos e disponibiliza o catálogo público de jogos. |
| `docs/` | Desenho, decisões técnicas e procedimentos de execução e validação em Markdown e PT-BR. O vínculo com o Oriens e o catálogo da software house será registrado na inicialização do projeto. |

O app atribui um identificador persistente a cada conta e usa esse identificador para selecionar o [perfil de dados do WebKit](https://developer.apple.com/documentation/webkit/wkwebsitedatastore/init%28foridentifier%3A%29). As páginas dos jogos e das lives rodam em WebViews separadas da interface do produto e sem acesso aos comandos internos do hub ou ao cofre. URLs informadas pelo usuário, cookies, histórico, preferências e credenciais salvas de jogos ficam no Mac. O catálogo público gerenciado pelo serviço contém os dados dos jogos listados, independentemente das contas dos usuários.

O servidor trata o e-mail como identificador sem confirmação de posse. O cadastro entrega um código de recuperação de uso único para o usuário guardar. A recuperação emite um novo código. O serviço usa hash para senhas e códigos, limita tentativas de autenticação e recuperação e não envia e-mails. Se o usuário perder a senha e o código, não haverá recuperação pelo e-mail. O vínculo com o Mac usa autorização de curta duração e de uso único, associada à ativação iniciada no app. [Diretrizes de autenticação e recuperação do NIST](https://pages.nist.gov/800-63-4/sp800-63b.html)

AppKit foi escolhido para controlar diretamente o layout, o ciclo de vida das WebViews e a barra de menus. Tauri foi avaliado como alternativa, mas sua [API de múltiplas WebViews](https://docs.rs/tauri/latest/src/tauri/window/mod.rs.html#1173) exige a opção `unstable`. [CEF](https://github.com/tauri-apps/cef-rs) fica como alternativa a reavaliar se o WebKit falhar com jogos prioritários, pois incorpora um motor que o projeto passa a distribuir e atualizar.

## Ordem de entrega e critérios de aceite

1. **Validar o WebKit no Mac.** Usar uma página de teste controlada para abrir quatro sessões independentes na mesma origem. Confirmar que cookies e armazenamento permanecem separados após alternar vistas e reiniciar. Medir CPU, memória do app e dos processos WebKit associados e impacto energético com 0, 1 e 4 sessões. Comparar janela em foco, minimizada e fechada com o app na barra de menus. Testar com pelo menos um jogo compatível com o uso multi-conta antes do lançamento. O primeiro jogo e a meta numérica de consumo ainda serão definidos a partir da validação. [Comportamento do WebKit em segundo plano](https://webkit.org/blog/8970/how-web-content-can-affect-power-usage/)
2. **Entregar o fluxo local.** Implementar criação de abas, agrupamento por jogo, limite simultâneo, persistência, foco, grade e barra de menus. Verificar a restauração dos perfis, a navegação por teclado e os estados de abertura e encerramento das sessões.
3. **Validar recuperação e histórico.** Reproduzir interrupções com a página de teste. Confirmar que a recuperação reutiliza o perfil, que as tentativas terminam ou são canceladas quando a sessão é encerrada, e que histórico e alertas refletem o resultado. Exercitar suspensão e retomada no Mac.
4. **Integrar conta do hub e ativação.** Implementar cadastro, login, recuperação e vínculo no navegador padrão. Testar reutilização de código rejeitada, vínculo revogado, tentativas concorrentes e continuidade local durante indisponibilidade do serviço após o vínculo.
5. **Integrar lives, catálogo e cofre.** Reproduzir uma live pública de cada serviço no painel enquanto uma conta de jogo permanece ativa e medir o consumo com a live aberta e após fechá-la. Verificar a criação de conta a partir do catálogo, a abertura da ficha correta no TopIdle e a consulta à última lista disponível durante indisponibilidade do serviço. Com dados de teste, validar o ciclo de salvar, consultar, editar e excluir no cofre, exigir autenticação local para revelar ou copiar e conferir que os segredos não aparecem no SQLite, nos logs ou no tráfego do hub.
6. **Preparar e publicar a versão gratuita.** Automatizar formatação, Clippy, testes e build no macOS. Validar a instalação do `.dmg` em um Mac limpo e publicar no GitHub Releases com instruções e compatibilidade conhecida. A proposta aprovada inclui assinatura Developer ID e notarização antes da distribuição pública. [GitHub Releases](https://docs.github.com/en/repositories/releasing-projects-on-github/managing-releases-in-a-repository) · [Notarização da Apple](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/)

Sincronização, abas auxiliares para wiki e mercado, extensões, gamificação, canais externos de alerta e cobrança são possibilidades para versões futuras.
