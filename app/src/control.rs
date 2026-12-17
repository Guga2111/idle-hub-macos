use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::WindowState;
use crate::login_vault::GameLoginDraft;
use crate::model::ViewMode;

fn single_click() -> u8 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ControlCommand {
    Status,
    OpenNewTabPanel {
        group_id: Option<String>,
    },
    CancelNewTab,
    OpenHistoryPanel,
    CloseHistoryPanel,
    OpenCatalogPanel,
    CloseCatalogPanel,
    RefreshCatalog,
    /// Aciona **Adicionar conta** na ficha `game_id`; com `submit`, envia o
    /// formulário de nova aba preenchido (opcionalmente com `account_name`).
    AddAccountFromCatalog {
        game_id: String,
        account_name: Option<String>,
        #[serde(default)]
        submit: bool,
    },
    /// Aciona **Votar no TopIdle** na ficha `game_id`: abre no painel lateral, ou
    /// no navegador padrão com `in_browser` (o ⌘+clique; com
    /// `--capture-browser-url-for-testing`, só registra o link).
    VoteOnTopidle {
        game_id: String,
        #[serde(default)]
        in_browser: bool,
    },
    /// **Ranking mensal do TopIdle**: painel lateral, ou navegador com `in_browser`.
    OpenTopidleRanking {
        #[serde(default)]
        in_browser: bool,
    },
    /// Clica **Abrir no navegador** no painel lateral.
    OpenWebPanelInBrowser,
    /// Gancho de teste do perfil do painel: com `value`, grava um cookie
    /// persistente `name` de `topidle.com` no perfil do painel; sempre responde
    /// se o cookie existe no perfil do painel e em cada perfil de jogo aberto.
    WebPanelCookieForTesting {
        name: String,
        value: Option<String>,
    },
    OpenLivePanel,
    /// Simula colar o link no painel de lives e clicar em **Abrir canal** (a
    /// página completa do canal, com chat, no painel). Com `in_browser`, é o
    /// ⌘+clique: o canal vai para o navegador padrão (com
    /// `--capture-browser-url-for-testing`, só registra o link).
    OpenLiveChannelPage {
        url: String,
        #[serde(default)]
        in_browser: bool,
    },
    /// Simula colar o link no painel de lives e clicar em **Assistir** (só o
    /// player); `in_browser` é o ⌘+clique.
    PlayLiveChannel {
        url: String,
        #[serde(default)]
        in_browser: bool,
    },
    /// Simula colar o link no painel de lives e clicar em **Abrir no navegador**.
    OpenLiveInBrowser {
        url: String,
    },
    CloseLivePanel,
    /// Solta a divisória do painel lateral na largura pedida, como ao fim de um arraste:
    /// aplica os limites, guarda no `app_state` e responde com o `status`.
    SetLivePanelWidth {
        width: f64,
    },
    RetrySession {
        account_id: String,
    },
    TriggerWake,
    TerminateWebContent {
        account_id: String,
    },
    GetHistory {
        account_id: Option<String>,
        limit: Option<usize>,
    },
    SubmitNewTab {
        url: String,
        game_name: Option<String>,
        account_name: Option<String>,
    },
    SelectAccount {
        account_id: String,
    },
    SetViewMode {
        mode: String,
    },
    ToggleViewMode,
    /// Seleciona o grupo como o clique no cabeçalho da barra lateral.
    SelectGroup {
        group_id: String,
    },
    /// `expanded`, `compact` ou `hidden`.
    SetSidebarMode {
        mode: String,
    },
    /// Clica um controle visível da barra lateral ou superior pelo nome
    /// (`top_bar.sidebar`, `sidebar.compact`, `rail.expand`, `group:<id>:select`…).
    ClickControl {
        control: String,
    },
    /// Põe na fila do app uma tecla real (keyDown e keyUp), entregue como a do usuário:
    /// atalhos do menu primeiro, depois o first responder.
    PostKey {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    /// Torna o controle nomeado o first responder; `accepted` diz se o AppKit aceitou.
    FocusControl {
        control: String,
    },
    /// Põe na fila do app cliques reais do mouse no centro de um controle nomeado, como em
    /// `ClickControl`; o AppKit decide o alvo pelo hit-testing. `click_count = 2` é o duplo
    /// clique. A resposta sai antes de os eventos serem tratados: consulte o status depois.
    PointerClick {
        control: String,
        #[serde(default = "single_click")]
        click_count: u8,
    },
    /// Redimensiona a área de conteúdo da janela (o AppKit respeita o tamanho mínimo).
    ResizeWindow {
        width: f64,
        height: f64,
    },
    SelectGridTile {
        slot_index: usize,
    },
    FocusGridTile {
        slot_index: usize,
    },
    TriggerShortcut {
        key: String,
        #[serde(default)]
        modifiers: Vec<String>,
    },
    TriggerMenuBarItem {
        action: String,
    },
    TriggerWindowCloseButton,
    TriggerDockReopen,
    AdvanceKeyView {
        #[serde(default)]
        backward: bool,
    },
    CloseSession {
        account_id: String,
    },
    DeleteAccount {
        account_id: String,
    },
    /// Abre o cofre de login da conta (mostra usuário e nota, nunca a senha).
    OpenLoginPanel {
        account_id: String,
    },
    CloseLoginPanel,
    /// Preenche e envia o formulário do cofre (`username`, `password`, `note`);
    /// `password` vazio mantém a senha salva. `Debug` mascara os dados do login.
    SaveGameLogin {
        account_id: String,
        #[serde(flatten)]
        login: GameLoginDraft,
    },
    /// Exclui o login da conta, sem o diálogo de confirmação da interface.
    DeleteGameLogin {
        account_id: String,
    },
    /// Pede a autenticação local para `reveal` ou `copy`; o resultado aparece no `status`.
    /// A senha nunca volta pelo socket.
    RequestGameLoginSecret {
        account_id: String,
        action: String,
    },
    Window {
        state: String,
    },
    /// Avalia `script` na WebView da conta; `account_id = "panel"` usa a página do painel
    /// lateral (teste da largura da página do canal).
    EvalJs {
        account_id: String,
        script: String,
    },
    StartDeviceLink {
        hub_url: Option<String>,
        device_name: Option<String>,
    },
    CancelDeviceLink,
    VerifyDeviceLink,
    UnlinkDevice,
    Quit,
}

#[derive(Debug, Clone, Serialize)]
pub struct ControlResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ControlResponse {
    pub fn ok(data: Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(message.into()),
        }
    }
}

pub struct ControlEnvelope {
    pub command: ControlCommand,
    pub reply_tx: mpsc::Sender<ControlResponse>,
}

pub struct ControlServer {
    socket_path: PathBuf,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ControlServer {
    pub fn start<F>(
        socket_path: &Path,
        command_tx: mpsc::Sender<ControlEnvelope>,
        wake_main: F,
    ) -> io::Result<Self>
    where
        F: Fn() + Send + Sync + 'static,
    {
        if let Some(parent) = socket_path.parent() {
            fs::create_dir_all(parent)?;
        }
        if socket_path.exists() {
            let _ = fs::remove_file(socket_path);
        }

        let listener = UnixListener::bind(socket_path)?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop_flag);
        let wake = Arc::new(wake_main);

        let handle = thread::Builder::new()
            .name("idle-hub-control-ipc".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if thread_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(stream) = incoming {
                        let tx = command_tx.clone();
                        let wake_cb = Arc::clone(&wake);
                        let _ = thread::Builder::new()
                            .name("idle-hub-control-conn".into())
                            .spawn(move || {
                                let _ = handle_client(stream, &tx, &*wake_cb);
                            });
                    }
                }
            })?;

        Ok(Self {
            socket_path: socket_path.to_path_buf(),
            stop_flag,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        let woke = UnixStream::connect(&self.socket_path).is_ok();
        if let Some(handle) = self.handle.take() {
            if woke {
                let _ = handle.join();
            }
        }
        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_client(
    mut stream: UnixStream,
    command_tx: &mpsc::Sender<ControlEnvelope>,
    wake_main: &(dyn Fn() + Send + Sync),
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    let bytes = reader.read_line(&mut line)?;
    if bytes == 0 {
        return Ok(());
    }

    let response = match serde_json::from_str::<ControlCommand>(line.trim()) {
        Ok(command) => {
            if let ControlCommand::Window { ref state } = command {
                if let Err(err) = WindowState::parse(state) {
                    let payload = serde_json::to_string(&ControlResponse::err(err))
                        .unwrap_or_else(|_| "{\"ok\":false}".into());
                    writeln!(stream, "{payload}")?;
                    return stream.flush();
                }
            }
            if let ControlCommand::SetViewMode { ref mode } = command {
                if let Err(err) = ViewMode::parse(mode) {
                    let payload = serde_json::to_string(&ControlResponse::err(err))
                        .unwrap_or_else(|_| "{\"ok\":false}".into());
                    writeln!(stream, "{payload}")?;
                    return stream.flush();
                }
            }
            let (reply_tx, reply_rx) = mpsc::channel();
            if command_tx
                .send(ControlEnvelope { command, reply_tx })
                .is_err()
            {
                ControlResponse::err("loop principal indisponível")
            } else {
                wake_main();
                match reply_rx.recv_timeout(Duration::from_secs(15)) {
                    Ok(resp) => resp,
                    Err(_) => ControlResponse::err(
                        "tempo esgotado aguardando resposta da thread principal",
                    ),
                }
            }
        }
        Err(err) => ControlResponse::err(format!("comando JSON inválido: {err}")),
    };

    let serialized = serde_json::to_string(&response).unwrap_or_else(|_| {
        json!({"ok": false, "error": "falha ao serializar resposta"}).to_string()
    });
    writeln!(stream, "{serialized}")?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn roundtrips_status_command_over_unix_socket() {
        let short = &Uuid::new_v4().simple().to_string()[..8];
        let sock = PathBuf::from(format!("/tmp/ihc-{short}.sock"));
        let (tx, rx) = mpsc::channel::<ControlEnvelope>();
        let mut server = ControlServer::start(&sock, tx, || {}).unwrap();

        let worker = thread::spawn(move || {
            let env = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(matches!(env.command, ControlCommand::Status));
            env.reply_tx
                .send(ControlResponse::ok(json!({"active_sessions": 2})))
                .unwrap();
        });

        let mut client = UnixStream::connect(&sock).unwrap();
        writeln!(client, "{{\"cmd\":\"status\"}}").unwrap();
        client.flush().unwrap();

        let mut resp_line = String::new();
        BufReader::new(client).read_line(&mut resp_line).unwrap();
        let parsed: Value = serde_json::from_str(resp_line.trim()).unwrap();
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["data"]["active_sessions"], json!(2));

        worker.join().unwrap();
        server.stop();
    }

    #[test]
    fn parses_view_mode_shortcut_and_menubar_control_commands() {
        let set_grid: ControlCommand =
            serde_json::from_str(r#"{"cmd":"set_view_mode","mode":"grid"}"#).unwrap();
        assert!(matches!(set_grid, ControlCommand::SetViewMode { mode } if mode == "grid"));

        let toggle: ControlCommand = serde_json::from_str(r#"{"cmd":"toggle_view_mode"}"#).unwrap();
        assert!(matches!(toggle, ControlCommand::ToggleViewMode));

        let shortcut: ControlCommand =
            serde_json::from_str(r#"{"cmd":"trigger_shortcut","key":"g","modifiers":["command"]}"#)
                .unwrap();
        assert!(matches!(
            shortcut,
            ControlCommand::TriggerShortcut { ref key, ref modifiers }
                if key == "g" && modifiers == &vec!["command".to_string()]
        ));

        let menu_bar: ControlCommand =
            serde_json::from_str(r#"{"cmd":"trigger_menu_bar_item","action":"show_window"}"#)
                .unwrap();
        assert!(matches!(
            menu_bar,
            ControlCommand::TriggerMenuBarItem { ref action } if action == "show_window"
        ));

        let focus_tile: ControlCommand =
            serde_json::from_str(r#"{"cmd":"focus_grid_tile","slot_index":2}"#).unwrap();
        assert!(matches!(
            focus_tile,
            ControlCommand::FocusGridTile { slot_index: 2 }
        ));

        let double_click: ControlCommand = serde_json::from_str(
            r#"{"cmd":"pointer_click","control":"grid:1:select","click_count":2}"#,
        )
        .unwrap();
        assert!(matches!(
            double_click,
            ControlCommand::PointerClick { ref control, click_count: 2 } if control == "grid:1:select"
        ));
        let single: ControlCommand =
            serde_json::from_str(r#"{"cmd":"pointer_click","control":"grid:0:focus"}"#).unwrap();
        assert!(matches!(
            single,
            ControlCommand::PointerClick { click_count: 1, .. }
        ));

        let space: ControlCommand =
            serde_json::from_str(r#"{"cmd":"post_key","key":" "}"#).unwrap();
        assert!(matches!(
            space,
            ControlCommand::PostKey { ref key, ref modifiers } if key == " " && modifiers.is_empty()
        ));
        let focus_control: ControlCommand =
            serde_json::from_str(r#"{"cmd":"focus_control","control":"grid:0:focus"}"#).unwrap();
        assert!(matches!(
            focus_control,
            ControlCommand::FocusControl { ref control } if control == "grid:0:focus"
        ));

        let advance_kv: ControlCommand =
            serde_json::from_str(r#"{"cmd":"advance_key_view","backward":true}"#).unwrap();
        assert!(matches!(
            advance_kv,
            ControlCommand::AdvanceKeyView { backward: true }
        ));

        let open_hist: ControlCommand =
            serde_json::from_str(r#"{"cmd":"open_history_panel"}"#).unwrap();
        assert!(matches!(open_hist, ControlCommand::OpenHistoryPanel));

        let close_hist: ControlCommand =
            serde_json::from_str(r#"{"cmd":"close_history_panel"}"#).unwrap();
        assert!(matches!(close_hist, ControlCommand::CloseHistoryPanel));

        let open_catalog: ControlCommand =
            serde_json::from_str(r#"{"cmd":"open_catalog_panel"}"#).unwrap();
        assert!(matches!(open_catalog, ControlCommand::OpenCatalogPanel));
        let refresh_catalog: ControlCommand =
            serde_json::from_str(r#"{"cmd":"refresh_catalog"}"#).unwrap();
        assert!(matches!(refresh_catalog, ControlCommand::RefreshCatalog));
        let add_from_catalog: ControlCommand = serde_json::from_str(
            r#"{"cmd":"add_account_from_catalog","game_id":"trimps","account_name":"Farm"}"#,
        )
        .unwrap();
        match add_from_catalog {
            ControlCommand::AddAccountFromCatalog {
                game_id,
                account_name,
                submit,
            } => {
                assert_eq!(game_id, "trimps");
                assert_eq!(account_name.as_deref(), Some("Farm"));
                assert!(!submit);
            }
            other => panic!("esperava AddAccountFromCatalog, obtido {other:?}"),
        }
        let vote: ControlCommand =
            serde_json::from_str(r#"{"cmd":"vote_on_topidle","game_id":"trimps"}"#).unwrap();
        match vote {
            ControlCommand::VoteOnTopidle {
                game_id,
                in_browser,
            } => {
                assert_eq!(game_id, "trimps");
                assert!(!in_browser, "o clique simples abre no painel");
            }
            other => panic!("esperava VoteOnTopidle, obtido {other:?}"),
        }
        let vote_browser: ControlCommand = serde_json::from_str(
            r#"{"cmd":"vote_on_topidle","game_id":"trimps","in_browser":true}"#,
        )
        .unwrap();
        assert!(matches!(
            vote_browser,
            ControlCommand::VoteOnTopidle {
                in_browser: true,
                ..
            }
        ));
        let save_login: ControlCommand = serde_json::from_str(
            r#"{"cmd":"save_game_login","account_id":"abc","username":"jogador","password":"S3nh@-do-socket","note":"nota-do-socket"}"#,
        )
        .unwrap();
        let rendered = format!("{save_login:?}");
        assert!(!rendered.contains("S3nh@-do-socket") && !rendered.contains("nota-do-socket"));
        assert!(!rendered.contains("jogador"));
        match save_login {
            ControlCommand::SaveGameLogin { account_id, login } => {
                assert_eq!(account_id, "abc");
                assert_eq!(login.username, "jogador");
                assert_eq!(login.password, "S3nh@-do-socket");
                assert_eq!(login.note, "nota-do-socket");
            }
            other => panic!("esperava SaveGameLogin, obtido {other:?}"),
        }
        let keep_password: ControlCommand = serde_json::from_str(
            r#"{"cmd":"save_game_login","account_id":"abc","username":"jogador"}"#,
        )
        .unwrap();
        assert!(matches!(
            keep_password,
            ControlCommand::SaveGameLogin { ref login, .. } if login.password.is_empty()
        ));
        let secret: ControlCommand = serde_json::from_str(
            r#"{"cmd":"request_game_login_secret","account_id":"abc","action":"copy"}"#,
        )
        .unwrap();
        assert!(matches!(
            secret,
            ControlCommand::RequestGameLoginSecret { ref action, .. } if action == "copy"
        ));

        let ranking: ControlCommand =
            serde_json::from_str(r#"{"cmd":"open_topidle_ranking"}"#).unwrap();
        assert!(matches!(
            ranking,
            ControlCommand::OpenTopidleRanking { in_browser: false }
        ));
        let ranking_browser: ControlCommand =
            serde_json::from_str(r#"{"cmd":"open_topidle_ranking","in_browser":true}"#).unwrap();
        assert!(matches!(
            ranking_browser,
            ControlCommand::OpenTopidleRanking { in_browser: true }
        ));
        assert!(matches!(
            serde_json::from_str::<ControlCommand>(r#"{"cmd":"open_web_panel_in_browser"}"#)
                .unwrap(),
            ControlCommand::OpenWebPanelInBrowser
        ));
        match serde_json::from_str::<ControlCommand>(
            r#"{"cmd":"open_live_channel_page","url":"https://kick.com/xqc"}"#,
        )
        .unwrap()
        {
            ControlCommand::OpenLiveChannelPage { url, in_browser } => {
                assert_eq!(url, "https://kick.com/xqc");
                assert!(!in_browser, "o clique simples abre no painel");
            }
            other => panic!("esperava OpenLiveChannelPage, obtido {other:?}"),
        }
        assert!(matches!(
            serde_json::from_str::<ControlCommand>(
                r#"{"cmd":"open_live_channel_page","url":"https://kick.com/xqc","in_browser":true}"#,
            )
            .unwrap(),
            ControlCommand::OpenLiveChannelPage {
                in_browser: true,
                ..
            }
        ));
        assert!(matches!(
            serde_json::from_str::<ControlCommand>(
                r#"{"cmd":"play_live_channel","url":"https://www.twitch.tv/gaules"}"#,
            )
            .unwrap(),
            ControlCommand::PlayLiveChannel {
                in_browser: false,
                ..
            }
        ));
        assert!(matches!(
            serde_json::from_str::<ControlCommand>(
                r#"{"cmd":"open_live_in_browser","url":"https://www.twitch.tv/gaules"}"#,
            )
            .unwrap(),
            ControlCommand::OpenLiveInBrowser { .. }
        ));
        match serde_json::from_str::<ControlCommand>(
            r#"{"cmd":"web_panel_cookie_for_testing","name":"idle_hub_e2e","value":"1"}"#,
        )
        .unwrap()
        {
            ControlCommand::WebPanelCookieForTesting { name, value } => {
                assert_eq!(name, "idle_hub_e2e");
                assert_eq!(value.as_deref(), Some("1"));
            }
            other => panic!("esperava WebPanelCookieForTesting, obtido {other:?}"),
        }

        let wake: ControlCommand = serde_json::from_str(r#"{"cmd":"trigger_wake"}"#).unwrap();
        assert!(matches!(wake, ControlCommand::TriggerWake));

        let retry: ControlCommand =
            serde_json::from_str(r#"{"cmd":"retry_session","account_id":"abc"}"#).unwrap();
        assert!(matches!(
            retry,
            ControlCommand::RetrySession { ref account_id } if account_id == "abc"
        ));

        let hist_query: ControlCommand =
            serde_json::from_str(r#"{"cmd":"get_history","limit":25}"#).unwrap();
        assert!(matches!(
            hist_query,
            ControlCommand::GetHistory {
                account_id: None,
                limit: Some(25)
            }
        ));

        let start_link: ControlCommand = serde_json::from_str(
            r#"{"cmd":"start_device_link","hub_url":"http://127.0.0.1:3000","device_name":"Mac Test"}"#,
        )
        .unwrap();
        assert!(matches!(
            start_link,
            ControlCommand::StartDeviceLink {
                hub_url: Some(ref u),
                device_name: Some(ref n)
            } if u == "http://127.0.0.1:3000" && n == "Mac Test"
        ));

        let verify_link: ControlCommand =
            serde_json::from_str(r#"{"cmd":"verify_device_link"}"#).unwrap();
        assert!(matches!(verify_link, ControlCommand::VerifyDeviceLink));

        let unlink: ControlCommand = serde_json::from_str(r#"{"cmd":"unlink_device"}"#).unwrap();
        assert!(matches!(unlink, ControlCommand::UnlinkDevice));
    }
}
