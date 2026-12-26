//! Preferências globais do Idle Hub persistidas em `app_state` (SQLite) e helpers
//! de validação/normalização para zoom, áudio e recuperação automática.

use serde::{Deserialize, Serialize};

pub const DEFAULT_ZOOM_PERCENT: u16 = 100;
pub const MIN_ZOOM_PERCENT: u16 = 50;
pub const MAX_ZOOM_PERCENT: u16 = 200;
pub const ZOOM_STEP_PERCENT: u16 = 10;

pub const DEFAULT_FREEZE_TIMEOUT_SECS: u64 = 45;
pub const MIN_FREEZE_TIMEOUT_SECS: u64 = 15;
pub const MAX_FREEZE_TIMEOUT_SECS: u64 = 600;

pub const DEFAULT_DISCONNECT_REOPEN_SECS: u64 = 120;
pub const MIN_DISCONNECT_REOPEN_SECS: u64 = 30;
pub const MAX_DISCONNECT_REOPEN_SECS: u64 = 1_800;

pub const DEFAULT_RAM_ALERT_THRESHOLD_MB: u32 = 750;
pub const MIN_RAM_ALERT_THRESHOLD_MB: u32 = 256;
pub const MAX_RAM_ALERT_THRESHOLD_MB: u32 = 4_096;

pub const DEFAULT_AUTO_OPTIMIZE_RAM_HOURS: u8 = 0;
pub const MAX_AUTO_OPTIMIZE_RAM_HOURS: u8 = 24;

/// Cooldown padrão do lembrete de voto no TopIdle (12 horas).
pub const VOTE_REMINDER_COOLDOWN_SECS: i64 = 12 * 3_600;

/// Modo global de áudio do Idle Hub (3 estados).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMuteMode {
    /// Áudio dos jogos e sons de alertas ativos.
    #[default]
    Normal,
    /// Silencia as abas de jogo, mantendo sons de alertas do Idle Hub (Shiny, Radar, atenção).
    MuteGame,
    /// Silencia jogos e todos os sons de notificações/alertas do Idle Hub.
    MuteAll,
}

impl AudioMuteMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::MuteGame => "mute_game",
            Self::MuteAll => "mute_all",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "normal" | "som" | "ativo" => Ok(Self::Normal),
            "mute_game" | "mute-game" | "jogo" => Ok(Self::MuteGame),
            "mute_all" | "mute-all" | "tudo" => Ok(Self::MuteAll),
            other => Err(format!(
                "modo de áudio inválido '{other}'; use normal, mute_game ou mute_all"
            )),
        }
    }

    /// Próximo estado no ciclo do botão de áudio da barra superior.
    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::MuteGame,
            Self::MuteGame => Self::MuteAll,
            Self::MuteAll => Self::Normal,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Normal => "Som ativo",
            Self::MuteGame => "Mute jogo",
            Self::MuteAll => "Mute tudo",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Normal => "Som ativo (jogos e alertas)",
            Self::MuteGame => "Mute jogo (mantém alertas do app)",
            Self::MuteAll => "Mute tudo (silencia jogos e alertas)",
        }
    }

    pub fn mutes_games(self) -> bool {
        matches!(self, Self::MuteGame | Self::MuteAll)
    }

    pub fn mutes_alerts(self) -> bool {
        matches!(self, Self::MuteAll)
    }
}

/// Tema de design global do Idle Hub.
/// Aplicado simultaneamente ao chrome nativo AppKit e à UI WebKit da Central pokeAFK.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignTheme {
    /// Obsidiana: superfícies escuras neutras, bordas precisas e acento cobalto.
    #[default]
    Linear,
    /// Esmeralda: grafite carbono neutro com acento esmeralda unificado para métricas.
    Supabase,
    /// Âmbar: carvão quente no escuro, papel claro e acento cobre-âmbar para longas sessões.
    Claude,
    /// GBA Clássico: pixel 8-bit, cartucho cinza/índigo e azul Game Boy Advance.
    Arcade,
    /// Pokébola Arcade: pixel 8-bit, gabinete grafite neutro e vermelho Pokébola.
    ArcadeCrimson,
    /// Fliperama Neon: pixel 8-bit, gabinete escuro e ciano elétrico de fliperama.
    ArcadeCyber,
}

impl DesignTheme {
    pub const ALL: [Self; 6] = [
        Self::Linear,
        Self::Supabase,
        Self::Claude,
        Self::Arcade,
        Self::ArcadeCrimson,
        Self::ArcadeCyber,
    ];

    pub fn is_arcade(self) -> bool {
        matches!(self, Self::Arcade | Self::ArcadeCrimson | Self::ArcadeCyber)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linear => "linear",
            Self::Supabase => "supabase",
            Self::Claude => "claude",
            Self::Arcade => "arcade",
            Self::ArcadeCrimson => "arcade_crimson",
            Self::ArcadeCyber => "arcade_cyber",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Linear => 0,
            Self::Supabase => 1,
            Self::Claude => 2,
            Self::Arcade => 3,
            Self::ArcadeCrimson => 4,
            Self::ArcadeCyber => 5,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::Supabase,
            2 => Self::Claude,
            3 => Self::Arcade,
            4 => Self::ArcadeCrimson,
            5 => Self::ArcadeCyber,
            _ => Self::Linear,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "linear" | "linear_craft" | "obsidian" | "obsidiana" => Ok(Self::Linear),
            "supabase" | "supabase_emerald" | "emerald" | "esmeralda" => Ok(Self::Supabase),
            "claude" | "claude_warm" | "warm" | "ambar" | "âmbar" => Ok(Self::Claude),
            "arcade" | "arcade_gba" | "gba" | "gameboy" | "game_boy" | "pixel" | "retro"
            | "8bit" => Ok(Self::Arcade),
            "arcade_crimson" | "arcade-crimson" | "pokeball" | "pokebola" | "famicom"
            | "crimson" => Ok(Self::ArcadeCrimson),
            "arcade_cyber" | "arcade-cyber" | "neon" | "fliperama" | "cyber" => {
                Ok(Self::ArcadeCyber)
            }
            other => Err(format!(
                "tema de design inválido '{other}'; use linear, supabase, claude, arcade, arcade_crimson ou arcade_cyber"
            )),
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Linear => "Obsidiana",
            Self::Supabase => "Esmeralda",
            Self::Claude => "Âmbar",
            Self::Arcade => "GBA Clássico",
            Self::ArcadeCrimson => "Pokébola Arcade",
            Self::ArcadeCyber => "Fliperama Neon",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Linear => "Escuro neutro · Acento cobalto · Alta precisão",
            Self::Supabase => "Grafite carbono · Acento esmeralda · Foco em dados",
            Self::Claude => "Carvão quente · Acento cobre · Conforto visual",
            Self::Arcade => "Pixel 8-bit · Base índigo GBA · Acento azul clássico",
            Self::ArcadeCrimson => "Pixel 8-bit · Gabinete grafite · Vermelho Pokébola",
            Self::ArcadeCyber => "Pixel 8-bit · Gabinete escuro · Ciano elétrico",
        }
    }

    pub fn reference_tag(self) -> &'static str {
        match self {
            Self::Linear => "Padrão",
            Self::Supabase => "Métricas",
            Self::Claude => "Suave",
            Self::Arcade => "Arcade GBA",
            Self::ArcadeCrimson => "Arcade Red",
            Self::ArcadeCyber => "Arcade Neon",
        }
    }
}

/// Preferências globais do aplicativo persistidas localmente em `app_state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    pub design_theme: DesignTheme,
    pub audio_mute_mode: AudioMuteMode,
    pub auto_reopen_enabled: bool,
    pub freeze_timeout_secs: u64,
    pub disconnect_reopen_secs: u64,
    pub open_accounts_on_startup: bool,
    pub alerts_enabled: bool,
    pub alert_sound_enabled: bool,
    #[serde(default = "default_ram_alert_threshold_mb")]
    pub ram_alert_threshold_mb: u32,
    #[serde(default)]
    pub auto_optimize_ram_hours: u8,
    #[serde(default = "default_true")]
    pub vote_reminder_enabled: bool,
    pub dismissed_update_version: Option<String>,
    pub last_update_check_at: Option<i64>,
}

fn default_ram_alert_threshold_mb() -> u32 {
    DEFAULT_RAM_ALERT_THRESHOLD_MB
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            design_theme: DesignTheme::Linear,
            audio_mute_mode: AudioMuteMode::Normal,
            auto_reopen_enabled: true,
            freeze_timeout_secs: DEFAULT_FREEZE_TIMEOUT_SECS,
            disconnect_reopen_secs: DEFAULT_DISCONNECT_REOPEN_SECS,
            open_accounts_on_startup: true,
            alerts_enabled: true,
            alert_sound_enabled: true,
            ram_alert_threshold_mb: DEFAULT_RAM_ALERT_THRESHOLD_MB,
            auto_optimize_ram_hours: DEFAULT_AUTO_OPTIMIZE_RAM_HOURS,
            vote_reminder_enabled: true,
            dismissed_update_version: None,
            last_update_check_at: None,
        }
    }
}

impl AppSettings {
    /// Normaliza limites numéricos e limpa strings vazias.
    pub fn sanitized(mut self) -> Self {
        self.freeze_timeout_secs = clamp_freeze_timeout_secs(self.freeze_timeout_secs);
        self.disconnect_reopen_secs = clamp_disconnect_reopen_secs(self.disconnect_reopen_secs);
        self.ram_alert_threshold_mb = clamp_ram_alert_threshold_mb(self.ram_alert_threshold_mb);
        self.auto_optimize_ram_hours = self
            .auto_optimize_ram_hours
            .min(MAX_AUTO_OPTIMIZE_RAM_HOURS);
        self.dismissed_update_version = self
            .dismissed_update_version
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string);
        self
    }

    /// Indica se uma conta deve estar silenciada considerando mute individual e global.
    pub fn is_account_effectively_muted(&self, account_muted: bool) -> bool {
        account_muted || self.audio_mute_mode.mutes_games()
    }

    /// Indica se notificações do app estão habilitadas.
    pub fn should_dispatch_alert(&self) -> bool {
        self.alerts_enabled
    }

    /// Indica se alertas devem reproduzir som (respeita `MuteGame` vs `MuteAll`).
    pub fn should_play_alert_sound(&self) -> bool {
        self.alerts_enabled && self.alert_sound_enabled && !self.audio_mute_mode.mutes_alerts()
    }
}

pub fn clamp_zoom_percent(zoom_percent: u16) -> u16 {
    zoom_percent.clamp(MIN_ZOOM_PERCENT, MAX_ZOOM_PERCENT)
}

pub fn step_zoom_percent(current: u16, delta: i16) -> u16 {
    let next = (i32::from(clamp_zoom_percent(current)) + i32::from(delta))
        .clamp(i32::from(MIN_ZOOM_PERCENT), i32::from(MAX_ZOOM_PERCENT));
    next as u16
}

pub fn zoom_factor(zoom_percent: u16) -> f64 {
    f64::from(clamp_zoom_percent(zoom_percent)) / 100.0
}

pub fn clamp_freeze_timeout_secs(secs: u64) -> u64 {
    secs.clamp(MIN_FREEZE_TIMEOUT_SECS, MAX_FREEZE_TIMEOUT_SECS)
}

pub fn clamp_disconnect_reopen_secs(secs: u64) -> u64 {
    secs.clamp(MIN_DISCONNECT_REOPEN_SECS, MAX_DISCONNECT_REOPEN_SECS)
}

pub fn clamp_ram_alert_threshold_mb(mb: u32) -> u32 {
    mb.clamp(MIN_RAM_ALERT_THRESHOLD_MB, MAX_RAM_ALERT_THRESHOLD_MB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_mute_mode_cycles_and_applies_alert_rules() {
        assert_eq!(AudioMuteMode::Normal.next(), AudioMuteMode::MuteGame);
        assert_eq!(AudioMuteMode::MuteGame.next(), AudioMuteMode::MuteAll);
        assert_eq!(AudioMuteMode::MuteAll.next(), AudioMuteMode::Normal);

        let mut settings = AppSettings::default();
        assert!(!settings.is_account_effectively_muted(false));
        assert!(settings.is_account_effectively_muted(true));
        assert!(settings.should_play_alert_sound());

        settings.audio_mute_mode = AudioMuteMode::MuteGame;
        assert!(settings.is_account_effectively_muted(false));
        assert!(settings.should_play_alert_sound());

        settings.audio_mute_mode = AudioMuteMode::MuteAll;
        assert!(settings.is_account_effectively_muted(false));
        assert!(!settings.should_play_alert_sound());
        assert!(settings.should_dispatch_alert());

        // Alertas ou som de alerta desativados explicitamente
        settings.audio_mute_mode = AudioMuteMode::Normal;
        settings.alert_sound_enabled = false;
        assert!(settings.should_dispatch_alert());
        assert!(!settings.should_play_alert_sound());

        settings.alert_sound_enabled = true;
        settings.alerts_enabled = false;
        assert!(!settings.should_dispatch_alert());
        assert!(!settings.should_play_alert_sound());
    }

    #[test]
    fn audio_mute_mode_parses_known_values_and_rejects_unknown() {
        assert_eq!(AudioMuteMode::parse("normal"), Ok(AudioMuteMode::Normal));
        assert_eq!(AudioMuteMode::parse("  SOM "), Ok(AudioMuteMode::Normal));
        assert_eq!(
            AudioMuteMode::parse("mute_game"),
            Ok(AudioMuteMode::MuteGame)
        );
        assert_eq!(AudioMuteMode::parse("mute-all"), Ok(AudioMuteMode::MuteAll));
        assert!(AudioMuteMode::parse("invalido").is_err());
    }

    #[test]
    fn design_theme_parses_and_roundtrips_indices() {
        for (idx, theme) in DesignTheme::ALL.iter().enumerate() {
            assert_eq!(theme.index(), idx);
            assert_eq!(DesignTheme::from_index(idx), *theme);
            assert_eq!(DesignTheme::parse(theme.as_str()), Ok(*theme));
        }
        assert_eq!(DesignTheme::parse("  CLAUDE "), Ok(DesignTheme::Claude));
        assert_eq!(DesignTheme::parse("emerald"), Ok(DesignTheme::Supabase));
        assert_eq!(DesignTheme::parse("gameboy"), Ok(DesignTheme::Arcade));
        assert_eq!(DesignTheme::parse("gba"), Ok(DesignTheme::Arcade));
        assert_eq!(
            DesignTheme::parse("pokebola"),
            Ok(DesignTheme::ArcadeCrimson)
        );
        assert_eq!(DesignTheme::parse("neon"), Ok(DesignTheme::ArcadeCyber));
        assert!(DesignTheme::Arcade.is_arcade());
        assert!(DesignTheme::ArcadeCrimson.is_arcade());
        assert!(DesignTheme::ArcadeCyber.is_arcade());
        assert!(!DesignTheme::Linear.is_arcade());
        assert!(DesignTheme::parse("desconhecido").is_err());
    }

    #[test]
    fn zoom_and_timeouts_are_clamped_safely() {
        assert_eq!(clamp_zoom_percent(10), MIN_ZOOM_PERCENT);
        assert_eq!(clamp_zoom_percent(500), MAX_ZOOM_PERCENT);
        assert_eq!(clamp_zoom_percent(125), 125);
        assert_eq!(step_zoom_percent(100, 10), 110);
        assert_eq!(step_zoom_percent(100, -10), 90);
        assert_eq!(step_zoom_percent(50, -10), 50);
        assert_eq!(step_zoom_percent(200, 10), 200);
        assert!((zoom_factor(120) - 1.2).abs() < f64::EPSILON);

        let s = AppSettings {
            freeze_timeout_secs: 2,
            disconnect_reopen_secs: 99_999,
            dismissed_update_version: Some("   ".to_string()),
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(s.freeze_timeout_secs, MIN_FREEZE_TIMEOUT_SECS);
        assert_eq!(s.disconnect_reopen_secs, MAX_DISCONNECT_REOPEN_SECS);
        assert_eq!(s.dismissed_update_version, None);

        let s2 = AppSettings {
            freeze_timeout_secs: 9_999,
            disconnect_reopen_secs: 5,
            dismissed_update_version: Some("  0.4.0  ".to_string()),
            ..AppSettings::default()
        }
        .sanitized();
        assert_eq!(s2.freeze_timeout_secs, MAX_FREEZE_TIMEOUT_SECS);
        assert_eq!(s2.disconnect_reopen_secs, MIN_DISCONNECT_REOPEN_SECS);
        assert_eq!(s2.dismissed_update_version.as_deref(), Some("0.4.0"));
    }
}
