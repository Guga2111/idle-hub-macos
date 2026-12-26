//! Fila de lives parceiras do pokeAFK (aba **Lives** da Central).
//!
//! Organiza os canais da Twitch por prioridade, mostra quem está ao vivo e quanto custa cada
//! bônus. Assistir, abrir o baú e resgatar continuam sendo gestos do usuário na página oficial.

use serde::{Deserialize, Serialize};

use crate::live_channel::{parse_live_channel_link, LiveService};

pub const MAX_LIVE_QUEUE: usize = 12;
/// Intervalo entre consultas de quem está ao vivo.
pub const LIVE_STATUS_INTERVAL_SECS: i64 = 120;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LiveQueue {
    /// Canais da Twitch, do mais ao menos prioritário.
    pub channels: Vec<String>,
    /// Lives da Twitch no painel em 160p e com o volume em 1%.
    pub light_mode: bool,
    /// Avisar quando um canal da fila entra ao vivo.
    pub notify_live: bool,
}

impl Default for LiveQueue {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
            light_mode: true,
            notify_live: true,
        }
    }
}

impl LiveQueue {
    /// Aceita o link ou só o nome do canal.
    pub fn add(&mut self, raw: &str) -> Result<String, String> {
        let raw = raw.trim().trim_start_matches('@');
        let link = if raw.contains(['/', '.']) {
            raw.to_string()
        } else {
            format!("https://www.twitch.tv/{raw}")
        };
        let channel = parse_live_channel_link(&link).map_err(|err| err.to_string())?;
        if channel.service() != LiveService::Twitch {
            return Err("Por enquanto a fila aceita só canais da Twitch.".to_string());
        }
        let name = channel.channel().to_string();
        if self.channels.contains(&name) {
            return Err(format!("{name} já está na fila."));
        }
        if self.channels.len() >= MAX_LIVE_QUEUE {
            return Err(format!("A fila aceita até {MAX_LIVE_QUEUE} canais."));
        }
        self.channels.push(name.clone());
        Ok(name)
    }

    pub fn remove(&mut self, channel: &str) {
        self.channels.retain(|c| c != channel);
    }

    /// Sobe (`up`) ou desce o canal uma posição.
    pub fn shift(&mut self, channel: &str, up: bool) {
        let Some(from) = self.channels.iter().position(|c| c == channel) else {
            return;
        };
        let to = if up {
            from.checked_sub(1)
        } else {
            Some(from + 1)
        };
        if let Some(to) = to.filter(|to| *to < self.channels.len()) {
            self.channels.swap(from, to);
        }
    }
}

/// Bônus de live do pokeAFK: horas e custo em pontos de canal da Twitch, da tabela do cliente
/// público do jogo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LiveReward {
    pub kind: &'static str,
    pub label: &'static str,
    /// `(horas, pontos)`.
    pub tiers: [(u32, u32); 4],
}

pub const LIVE_REWARDS: [LiveReward; 3] = [
    LiveReward {
        kind: "xp",
        label: "+10% XP",
        tiers: [(1, 300), (3, 800), (5, 1_300), (10, 2_500)],
    },
    LiveReward {
        kind: "loot",
        label: "+10% Drop",
        tiers: [(1, 200), (3, 550), (5, 900), (10, 1_700)],
    },
    LiveReward {
        kind: "capture",
        label: "+10% Captura",
        tiers: [(1, 450), (3, 1_250), (5, 2_000), (10, 3_800)],
    },
];

/// Miniatura pública da live. Fora do ar, a Twitch redireciona para uma imagem padrão.
pub fn live_preview_url(channel: &str) -> String {
    format!("https://static-cdn.jtvnw.net/previews-ttv/live_user_{channel}-80x45.jpg")
}

/// Se a URL final da miniatura (depois dos redirecionamentos) é a de uma live no ar.
pub fn preview_means_live(final_url: &str) -> bool {
    final_url.contains("/previews-ttv/live_user_")
}

/// Preferências do próprio player da Twitch, gravadas antes de a página carregar. Desligar o
/// modo leve devolve o padrão da Twitch.
pub fn twitch_player_prefs_js(light: bool) -> String {
    format!(
        r#"(function () {{
  try {{
    var s = window.localStorage, light = {light};
    if (light) {{
      s.setItem("video-quality", '{{"default":"160p30"}}');
      s.setItem("volume", "0.01");
      s.setItem("video-muted", '{{"default":false}}');
      s.setItem("idleHubLightMode", "1");
    }} else if (s.getItem("idleHubLightMode")) {{
      ["video-quality", "volume", "video-muted", "idleHubLightMode"].forEach(function (k) {{ s.removeItem(k); }});
    }}
  }} catch (_err) {{}}
}})();"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_accepts_names_and_links_without_duplicates() {
        let mut q = LiveQueue::default();
        assert_eq!(q.add("Ovelhera").unwrap(), "ovelhera");
        assert_eq!(
            q.add("https://www.twitch.tv/paniclegends?x=1").unwrap(),
            "paniclegends"
        );
        assert!(q.add("@ovelhera").is_err());
        assert!(q.add("https://kick.com/alguem").is_err());
        assert!(q.add("nome com espaço").is_err());
        assert!(q.add("").is_err());
        for i in 2..MAX_LIVE_QUEUE {
            q.add(&format!("canal_{i}")).unwrap();
        }
        assert!(q.add("mais_um").is_err());
    }

    #[test]
    fn shift_respects_the_ends() {
        let mut q = LiveQueue::default();
        for c in ["aaaa", "bbbb", "cccc"] {
            q.add(c).unwrap();
        }
        q.shift("aaaa", true);
        q.shift("cccc", false);
        q.shift("cccc", true);
        assert_eq!(q.channels, ["aaaa", "cccc", "bbbb"]);
        q.remove("aaaa");
        assert_eq!(q.channels, ["cccc", "bbbb"]);
    }

    #[test]
    fn offline_channels_redirect_to_the_placeholder() {
        assert!(preview_means_live(&live_preview_url("ovelhera")));
        assert!(!preview_means_live(
            "https://static-cdn.jtvnw.net/ttv-static/404_preview-80x45.jpg"
        ));
    }
}
