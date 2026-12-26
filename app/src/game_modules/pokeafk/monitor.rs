//! Monitor de caçadas: transforma a leitura passiva de cada conta em estado e tarefas.

use serde::{Deserialize, Serialize};

use super::models::{AccountBagState, PokeAfkAlertPrefs};
use crate::topidle::VoteStatus;

/// Evento do `observer.js` com a leitura do monitor.
pub const MONITOR_EVENT: &str = "monitor";
/// Sem leitura por mais que isso, o estado da conta deixa de ser confiável (o observer confirma a
/// cada 30 s mesmo sem mudança).
pub const MONITOR_STALE_SECS: i64 = 90;
const MAX_TEXT_CHARS: usize = 80;

/// Ganhos da sessão, lidos do Analisador do jogo. Só mudam com ele aberto.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
pub struct HuntSession {
    pub elapsed: Option<String>,
    pub net: Option<f64>,
    pub net_per_hour: Option<f64>,
    pub trainer_xp: Option<f64>,
    pub trainer_xp_per_hour: Option<f64>,
    pub mon_xp: Option<f64>,
    pub mon_xp_per_hour: Option<f64>,
    pub kills: Option<f64>,
    pub catches: Option<f64>,
    pub shinies_seen: Option<f64>,
    pub shinies_caught: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
pub struct LeadPokemon {
    pub name: String,
    pub level: Option<u32>,
    pub shiny: bool,
    pub xp_percent: Option<f64>,
}

/// O que a tela do jogo mostra agora.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all(deserialize = "camelCase"))]
pub struct MonitorReading {
    /// O treinador está dentro do jogo (HUD na tela).
    pub in_game: bool,
    /// O jogo desconectou esta aba (outra sessão, sobrecarga, nome trocado).
    pub disconnected: Option<String>,
    /// `None` quando o botão de caça não está na tela.
    pub hunting: Option<bool>,
    /// O jogo oferece voltar à última caçada.
    pub can_return: bool,
    pub place: Option<String>,
    pub fainted: u32,
    pub lead: Option<LeadPokemon>,
    pub session: Option<HuntSession>,
}

/// Leitura do monitor em uma mensagem do observer; `None` para os outros eventos.
pub fn parse_monitor_reading(raw: &str) -> Option<MonitorReading> {
    #[derive(Deserialize)]
    struct Envelope {
        event: Option<String>,
        payload: Option<String>,
    }
    let envelope: Envelope = serde_json::from_str(raw).ok()?;
    if envelope.event.as_deref() != Some(MONITOR_EVENT) {
        return None;
    }
    let mut reading: MonitorReading = serde_json::from_str(&envelope.payload?).ok()?;
    let clip = |text: &mut String| *text = text.trim().chars().take(MAX_TEXT_CHARS).collect();
    reading.disconnected.as_mut().map(clip);
    reading.place.as_mut().map(clip);
    if let Some(lead) = reading.lead.as_mut() {
        clip(&mut lead.name);
    }
    if let Some(elapsed) = reading.session.as_mut().and_then(|s| s.elapsed.as_mut()) {
        clip(elapsed);
    }
    Some(reading)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HuntState {
    /// A conta não está aberta no Idle Hub.
    Closed,
    /// Aberta, mas ainda sem leitura recente.
    Waiting,
    Disconnected,
    Login,
    Hunting,
    Paused,
    /// Em jogo, sem o botão de caça na tela (raid, castelo, menus).
    InGame,
}

impl HuntState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Closed => "Fechada",
            Self::Waiting => "Sem leitura",
            Self::Disconnected => "Desconectada",
            Self::Login => "Login",
            Self::Hunting => "Caçando",
            Self::Paused => "Pausada",
            Self::InGame => "Em jogo",
        }
    }

    pub fn of(session_open: bool, reading: Option<(&MonitorReading, i64)>, now: i64) -> Self {
        if !session_open {
            return Self::Closed;
        }
        let Some((reading, read_at)) = reading else {
            return Self::Waiting;
        };
        if now - read_at > MONITOR_STALE_SECS {
            return Self::Waiting;
        }
        if reading.disconnected.is_some() {
            return Self::Disconnected;
        }
        if !reading.in_game {
            return Self::Login;
        }
        match reading.hunting {
            Some(true) => Self::Hunting,
            Some(false) => Self::Paused,
            None => Self::InGame,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MonitorTask {
    /// `focus` leva à conta; `vote` abre a votação dela.
    pub action: &'static str,
    /// A conta não rende nada até isso ser feito.
    pub urgent: bool,
    pub text: String,
}

/// O que fazer na conta, do mais ao menos urgente.
pub fn account_tasks(
    state: HuntState,
    reading: Option<&MonitorReading>,
    bag: Option<&AccountBagState>,
    prefs: &PokeAfkAlertPrefs,
    vote: Option<VoteStatus>,
) -> Vec<MonitorTask> {
    let mut tasks = Vec::new();
    let mut focus = |urgent: bool, text: String| {
        tasks.push(MonitorTask {
            action: "focus",
            urgent,
            text,
        });
    };
    let place = reading.and_then(|r| r.place.as_deref());
    match state {
        HuntState::Closed => focus(true, "Abrir a conta".into()),
        HuntState::Waiting => focus(false, "Conferir a conta: o jogo não respondeu".into()),
        HuntState::Disconnected => focus(true, "Entrar de novo: o jogo desconectou".into()),
        HuntState::Login => focus(true, "Entrar no jogo".into()),
        HuntState::Paused => focus(
            true,
            match (reading.is_some_and(|r| r.can_return), place) {
                (true, Some(place)) => format!("Voltar à caça em {place}"),
                (true, None) => "Voltar à caça".into(),
                (false, _) => "Iniciar uma caçada".into(),
            },
        ),
        HuntState::Hunting | HuntState::InGame => {}
    }
    if matches!(
        state,
        HuntState::Hunting | HuntState::Paused | HuntState::InGame
    ) {
        let fainted = reading.map_or(0, |r| r.fainted);
        if fainted > 0 {
            focus(false, format!("Reviver {fainted} Pokémon do time"));
        }
        // Sem itens lidos, a Bolsa nunca foi aberta: zero não quer dizer que acabou.
        if let Some(bag) = bag.filter(|b| prefs.enabled && !b.items.is_empty()) {
            let (potions, balls) = (bag.potions(), bag.pokeballs());
            if potions < prefs.min_potions {
                focus(false, format!("Comprar poções (restam {potions})"));
            }
            if balls < prefs.min_pokeballs {
                focus(false, format!("Comprar Pokébolas (restam {balls})"));
            }
        }
    }
    if vote == Some(VoteStatus::Ready) {
        tasks.push(MonitorTask {
            action: "vote",
            urgent: false,
            text: "Votar no TopIdle".into(),
        });
    }
    tasks
}

/// Soma das sessões com leitura recente.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MonitorTotals {
    pub accounts: usize,
    pub hunting: usize,
    /// Contas que entraram na soma dos ganhos.
    pub with_session: usize,
    pub net: f64,
    pub net_per_hour: f64,
    pub trainer_xp: f64,
    pub trainer_xp_per_hour: f64,
    pub kills: f64,
    pub catches: f64,
    pub shinies_seen: f64,
    pub shinies_caught: f64,
}

impl MonitorTotals {
    pub fn add(&mut self, state: HuntState, fresh_session: Option<&HuntSession>) {
        self.accounts += 1;
        self.hunting += usize::from(state == HuntState::Hunting);
        let Some(s) = fresh_session else { return };
        self.with_session += 1;
        self.net += s.net.unwrap_or(0.0);
        self.kills += s.kills.unwrap_or(0.0);
        self.trainer_xp += s.trainer_xp.unwrap_or(0.0);
        self.catches += s.catches.unwrap_or(0.0);
        self.shinies_seen += s.shinies_seen.unwrap_or(0.0);
        self.shinies_caught += s.shinies_caught.unwrap_or(0.0);
        // Parada, a conta não rende por hora.
        if state == HuntState::Hunting {
            self.net_per_hour += s.net_per_hour.unwrap_or(0.0);
            self.trainer_xp_per_hour += s.trainer_xp_per_hour.unwrap_or(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::models::BagItemEntry;
    use super::*;
    use uuid::Uuid;

    fn texts(tasks: &[MonitorTask]) -> Vec<&str> {
        tasks.iter().map(|t| t.text.as_str()).collect()
    }

    #[test]
    fn parses_only_the_monitor_event_and_clips_page_text() {
        let payload = serde_json::json!({
            "inGame": true, "hunting": false, "canReturn": true, "place": "x".repeat(500),
            "session": { "net": -1200.0, "netPerHour": 5.0, "shiniesSeen": 2 }
        })
        .to_string();
        let raw = |event: &str| serde_json::json!({"event": event, "payload": payload}).to_string();
        let reading = parse_monitor_reading(&raw("monitor")).unwrap();
        assert_eq!(reading.place.as_ref().unwrap().len(), MAX_TEXT_CHARS);
        assert_eq!(reading.session.unwrap().net, Some(-1200.0));
        assert!(parse_monitor_reading(&raw("dom_inspect")).is_none());
        assert!(parse_monitor_reading("lixo").is_none());
    }

    #[test]
    fn state_follows_session_and_reading_age() {
        let hunting = MonitorReading {
            in_game: true,
            hunting: Some(true),
            ..Default::default()
        };
        let of = |open, r: Option<&MonitorReading>, age: i64| {
            HuntState::of(open, r.map(|r| (r, 1000 - age)), 1000)
        };
        assert_eq!(of(false, Some(&hunting), 0), HuntState::Closed);
        assert_eq!(of(true, None, 0), HuntState::Waiting);
        assert_eq!(of(true, Some(&hunting), 91), HuntState::Waiting);
        assert_eq!(of(true, Some(&hunting), 30), HuntState::Hunting);
        assert_eq!(
            of(true, Some(&MonitorReading::default()), 0),
            HuntState::Login
        );
        let lost = MonitorReading {
            disconnected: Some("casa".into()),
            ..hunting
        };
        assert_eq!(of(true, Some(&lost), 0), HuntState::Disconnected);
    }

    #[test]
    fn tasks_put_what_stops_the_account_first() {
        let prefs = PokeAfkAlertPrefs::default();
        let reading = MonitorReading {
            in_game: true,
            hunting: Some(false),
            can_return: true,
            place: Some("Burned Tower".into()),
            fainted: 2,
            ..Default::default()
        };
        let mut bag = AccountBagState::empty(Uuid::nil(), 0);
        let tasks = |bag: &AccountBagState, vote| {
            account_tasks(HuntState::Paused, Some(&reading), Some(bag), &prefs, vote)
        };
        assert_eq!(
            texts(&tasks(&bag, None)),
            ["Voltar à caça em Burned Tower", "Reviver 2 Pokémon do time"]
        );
        for (name, category, quantity) in [
            ("Hyper Potion", "healing", 10),
            ("Revive", "healing", 900),
            ("Ultra Ball", "pokeballs", 500),
        ] {
            bag.items.push(BagItemEntry {
                item_id: name.into(),
                name: name.into(),
                category: category.into(),
                quantity,
            });
        }
        let all = tasks(&bag, Some(VoteStatus::Ready));
        assert_eq!(
            texts(&all)[2..],
            ["Comprar poções (restam 10)", "Votar no TopIdle"]
        );
        assert!(all[0].urgent && !all[1].urgent);
        assert_eq!(all[3].action, "vote");
    }

    #[test]
    fn paused_accounts_keep_gains_but_not_the_hourly_rate() {
        let session = HuntSession {
            net: Some(100.0),
            net_per_hour: Some(50.0),
            ..Default::default()
        };
        let mut totals = MonitorTotals::default();
        totals.add(HuntState::Hunting, Some(&session));
        totals.add(HuntState::Paused, Some(&session));
        totals.add(HuntState::Login, None);
        assert_eq!((totals.accounts, totals.hunting), (3, 1));
        assert_eq!((totals.net, totals.net_per_hour), (200.0, 50.0));
    }
}
