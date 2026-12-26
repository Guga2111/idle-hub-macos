//! Links públicos do TopIdle (#268): votação por jogo e ranking mensal.
//!
//! Formato oficial documentado em <https://topidle.com/integracao.html>:
//! `https://topidle.com/jogo/<id-do-jogo>?votar=1`, em que `votar=1` inicia o
//! voto ao abrir a página e o usuário só confirma no próprio TopIdle.
//!
//! O TopIdle aceita também `playerIdentifier` (ID, nick ou código do jogador).
//! O hub **nunca** o envia: o link identifica apenas o jogo, sem dado de conta
//! de jogo, perfil, dispositivo ou usuário do hub. [`validate_topidle_link`] é
//! a guarda aplicada antes de carregar qualquer link no painel lateral ou de
//! entregá-lo ao navegador padrão, e só aceita os dois formatos públicos acima,
//! sem parâmetros extras.
//!
//! Depois de carregada, a página navega dentro do painel conforme
//! [`is_allowed_topidle_panel_navigation`]: o próprio TopIdle e os provedores do
//! login dele; o resto vai para o navegador padrão.

use std::fmt;

use url::Url;
use uuid::Uuid;

use crate::settings::VOTE_REMINDER_COOLDOWN_SECS;
use crate::url_policy::secure_web_host;

/// Host oficial do TopIdle (sem `www`, como nos links da documentação).
pub const TOPIDLE_HOST: &str = "topidle.com";

/// Ranking mensal completo dos jogos idle no TopIdle.
pub const TOPIDLE_RANKING_URL: &str = "https://topidle.com/jogos-idle-lancados";

const RANKING_PATH: &str = "/jogos-idle-lancados";
const GAME_PATH_PREFIX: &str = "/jogo/";
const VOTE_QUERY: &str = "votar=1";

/// Situação do voto de uma conta no TopIdle, pela contagem local de 12 h.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoteStatus {
    Ready,
    Active { remaining_secs: i64 },
}

impl VoteStatus {
    pub fn at(last_voted_at: Option<i64>, now: i64) -> Self {
        // Um relógio atrasado depois do voto não pode esticar a espera além do ciclo.
        let remaining = last_voted_at.map_or(0, |ts| {
            (ts + VOTE_REMINDER_COOLDOWN_SECS - now).min(VOTE_REMINDER_COOLDOWN_SECS)
        });
        if remaining > 0 {
            Self::Active {
                remaining_secs: remaining,
            }
        } else {
            Self::Ready
        }
    }

    /// Texto da pill: `Votar`, `Voto ativo · 6 h` ou, na última hora, `Voto ativo · 45 min`.
    pub fn label(self) -> String {
        match self {
            Self::Ready => "Votar".to_string(),
            Self::Active { remaining_secs } => {
                let minutes = (remaining_secs + 59) / 60;
                if minutes >= 60 {
                    format!("Voto ativo · {} h", (minutes + 59) / 60)
                } else {
                    format!("Voto ativo · {minutes} min")
                }
            }
        }
    }
}

/// Se a espera do voto terminou depois de `since` e até `now`: avisa uma vez por ciclo.
pub fn vote_became_ready(last_voted_at: Option<i64>, since: i64, now: i64) -> bool {
    last_voted_at
        .map(|ts| ts + VOTE_REMINDER_COOLDOWN_SECS)
        .is_some_and(|ready_at| since < ready_at && ready_at <= now)
}

/// Hosts que o quadro principal (e as janelas de login) do painel podem abrir com
/// uma página do TopIdle. Levantados só com GET públicos, sem logar:
/// - `discord.com`: **Entrar com Discord** redireciona o quadro principal de
///   `topidle.com/api/auth/discord/start` para `discord.com/oauth2/authorize`, que
///   volta para `topidle.com/api/auth/discord/callback`;
/// - `accounts.google.com`: o botão **Continuar com o Google** (Google Identity
///   Services) abre a escolha da conta em uma janela de `accounts.google.com`.
///
/// Comparação exata (sem subdomínios): `www.discord.com` ou `mail.google.com`, por
/// exemplo, não fazem parte do login e vão para o navegador padrão.
pub const TOPIDLE_PANEL_HOSTS: &[&str] = &[
    TOPIDLE_HOST,
    "discord.com",
    "accounts.google.com",
    "accounts.google.com.br",
    "accounts.youtube.com",
    "consent.google.com",
    "gds.google.com",
    "myaccount.google.com",
    "oauth2.googleapis.com",
];

/// Mesmo limite do servidor (`server/src/catalog.rs`).
pub const MAX_TOPIDLE_SLUG_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TopIdleLinkError {
    InvalidSlug(String),
    Malformed,
    NotHttps,
    NotOfficialHost,
    UnexpectedPort,
    EmbeddedCredentials,
    UnexpectedPath,
    UnexpectedQuery,
    UnexpectedFragment,
}

impl fmt::Display for TopIdleLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSlug(slug) => write!(
                f,
                "identificador TopIdle '{slug}' deve ter até {MAX_TOPIDLE_SLUG_CHARS} caracteres a-z, 0-9, - e começar/terminar com letra ou dígito"
            ),
            Self::Malformed => write!(f, "link do TopIdle malformado"),
            Self::NotHttps => write!(f, "link do TopIdle precisa usar https://"),
            Self::NotOfficialHost => write!(f, "link fora do host oficial {TOPIDLE_HOST}"),
            Self::UnexpectedPort => write!(f, "link do TopIdle não pode indicar porta"),
            Self::EmbeddedCredentials => {
                write!(f, "link do TopIdle não pode conter usuário ou senha")
            }
            Self::UnexpectedPath => write!(
                f,
                "link do TopIdle deve ser a página de um jogo ou o ranking mensal"
            ),
            Self::UnexpectedQuery => write!(
                f,
                "link do TopIdle só pode conter votar=1 (nenhum dado de conta ou usuário)"
            ),
            Self::UnexpectedFragment => write!(f, "link do TopIdle não pode conter fragmento"),
        }
    }
}

impl std::error::Error for TopIdleLinkError {}

/// Identificador do jogo no TopIdle: slug ASCII minúsculo (`a-z`, `0-9`, `-`),
/// como `sigma-project-poke-idle-57a09b`. Mesma regra do servidor.
pub fn validate_topidle_slug(slug: &str) -> Result<(), TopIdleLinkError> {
    let valid_chars = slug
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let valid_edges = slug
        .bytes()
        .next()
        .zip(slug.bytes().last())
        .is_some_and(|(first, last)| first.is_ascii_alphanumeric() && last.is_ascii_alphanumeric());
    if valid_chars && valid_edges && slug.len() <= MAX_TOPIDLE_SLUG_CHARS {
        Ok(())
    } else {
        Err(TopIdleLinkError::InvalidSlug(slug.to_string()))
    }
}

/// Mapeamento verificado de hosts conhecidos para seus slugs oficiais no TopIdle
/// (consultados na API pública `https://topidle.com/api/games`). Usado como fallback
/// quando o catálogo remoto do hub ainda não lista o jogo.
const KNOWN_TOPIDLE_HOSTS: &[(&str, &str, &str)] = &[
    ("pokeafk.io", "pokeafk-445391", "PokeAFK"),
    ("pokeafk.com", "pokeafk-com-c66265", "PokeAFK.com"),
    ("pokeidle.io", "pokeidle-io-5f9969", "PokeIdle.io"),
    ("pokeidleworld.com", "poke-idle-world", "Poke Idle World"),
    ("pokeidleworld.net", "poke-idle-world", "Poke Idle World"),
    ("pokeidle.world", "poke-idle-world", "Poke Idle World"),
    ("pokeworld.gg", "pokeworld-gg-cde4e9", "PokeWorld.gg"),
    (
        "sigmaproject.online",
        "sigma-project-poke-idle-57a09b",
        "Sigma Project",
    ),
    ("poke.sigmaproject.online", "xeosnar-3a2e9e", "Xeosnar"),
    (
        "pokelegacyonline.com.br",
        "poke-legacy-online-2e35da",
        "Poke Legacy Online",
    ),
    (
        "idlepokemoon.com.br",
        "idle-pokemoon-43659f",
        "Idle Poke Moon",
    ),
    ("poketrue.net", "poketrue-5b4a3a", "PokeTrue"),
    ("idledex.com", "idledex", "idleDEX"),
    (
        "foliary.com.br",
        "foliary-a-colonia-ganha-vida-ba190b",
        "Foliary",
    ),
    ("pokeidlemmo.com", "pokeidlemmo-d0dee1", "PokeIdleMMO"),
    ("multipoke.io", "multipoke-idle-ab10d8", "MultiPoke Idle"),
    (
        "pokeidle.online",
        "poke-idle-online-832e9d",
        "Poke Idle Online",
    ),
    (
        "ultimatepokeidle.com",
        "pokemon-ultimate-def1ec",
        "Ultimate Poke Idle",
    ),
    (
        "megapokeidle.io",
        "megapokeidle-io-e506d5",
        "MegaPokeIdle.io",
    ),
    ("poke.idlebr.com", "pokeidle-br-e17e3b", "PokeIdle BR"),
    (
        "pokeidlelegends.com",
        "pokeidle-legends-8dac5e",
        "PokeIdle Legends",
    ),
    (
        "pokeidlelegends.online",
        "poke-idle-legends-9e7d01",
        "Poke Idle Legends",
    ),
];

/// Resolve o `(slug, nome_exibicao)` oficial no TopIdle a partir do `group_key` (host)
/// e opcionalmente do nome do grupo exibido na sidebar.
pub fn known_topidle_game_for_host(
    group_key: &str,
    group_name_hint: Option<&str>,
) -> Option<(&'static str, &'static str)> {
    let norm = group_key.trim().to_ascii_lowercase();
    let host = norm.strip_prefix("www.").unwrap_or(&norm);
    if let Some((_, slug, name)) = KNOWN_TOPIDLE_HOSTS
        .iter()
        .find(|(known_host, _, _)| *known_host == host)
    {
        return Some((*slug, *name));
    }
    if let Some(hint) = group_name_hint {
        let h: String = hint
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        if !h.is_empty() {
            if let Some((_, slug, name)) = KNOWN_TOPIDLE_HOSTS.iter().find(|(_, _, known_name)| {
                let kn: String = known_name
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric())
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                kn == h
            }) {
                return Some((*slug, *name));
            }
        }
    }
    None
}

/// Deriva um UUID determinístico e persistente para o `WKWebsiteDataStore` do
/// painel de votação TopIdle de uma conta específica (`account_id`), mantendo o
/// login/cookies do TopIdle isolados por conta e separados da sessão do próprio jogo.
pub fn topidle_data_store_uuid_for_account(account_id: Uuid) -> Uuid {
    let mut input = Vec::with_capacity(48);
    input.extend_from_slice(b"idle-hub:topidle-account-panel:v1:");
    input.extend_from_slice(account_id.as_bytes());
    let digest = crate::updater::sha256_bytes(&input);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// Link oficial de votação do jogo `slug`: só o identificador do jogo.
pub fn topidle_vote_url(slug: &str) -> Result<String, TopIdleLinkError> {
    validate_topidle_slug(slug)?;
    validate_topidle_link(&format!(
        "https://{TOPIDLE_HOST}{GAME_PATH_PREFIX}{slug}?{VOTE_QUERY}"
    ))
}

/// Guarda antes do navegador padrão: aceita somente
/// `https://topidle.com/jogo/<slug>?votar=1` e
/// `https://topidle.com/jogos-idle-lancados`, e devolve a forma canônica.
pub fn validate_topidle_link(raw: &str) -> Result<String, TopIdleLinkError> {
    if raw.trim() != raw || raw.chars().any(char::is_control) {
        return Err(TopIdleLinkError::Malformed);
    }
    let url = Url::parse(raw).map_err(|_| TopIdleLinkError::Malformed)?;
    if url.scheme() != "https" {
        return Err(TopIdleLinkError::NotHttps);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(TopIdleLinkError::EmbeddedCredentials);
    }
    if url.host_str() != Some(TOPIDLE_HOST) {
        return Err(TopIdleLinkError::NotOfficialHost);
    }
    if url.port().is_some() {
        return Err(TopIdleLinkError::UnexpectedPort);
    }
    if url.fragment().is_some() {
        return Err(TopIdleLinkError::UnexpectedFragment);
    }
    let path = url.path();
    let expected_query = if path == RANKING_PATH {
        None
    } else if let Some(slug) = path.strip_prefix(GAME_PATH_PREFIX) {
        validate_topidle_slug(slug).map_err(|_| TopIdleLinkError::UnexpectedPath)?;
        Some(VOTE_QUERY)
    } else {
        return Err(TopIdleLinkError::UnexpectedPath);
    };
    if url.query() != expected_query {
        return Err(TopIdleLinkError::UnexpectedQuery);
    }
    Ok(url.into())
}

/// Decide se o painel pode abrir `url` no quadro principal ou em uma janela de
/// login: somente HTTPS na porta padrão, sem credenciais, em [`TOPIDLE_PANEL_HOSTS`].
pub fn is_allowed_topidle_panel_navigation(url: &str) -> bool {
    secure_web_host(url).is_some_and(|host| TOPIDLE_PANEL_HOSTS.contains(&host.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_official_vote_url_for_each_game() {
        assert_eq!(
            topidle_vote_url("sigma-project-poke-idle-57a09b").unwrap(),
            "https://topidle.com/jogo/sigma-project-poke-idle-57a09b?votar=1"
        );
        assert_eq!(
            topidle_vote_url("idledex").unwrap(),
            "https://topidle.com/jogo/idledex?votar=1"
        );
        // Cada jogo recebe o próprio link (nada é compartilhado entre fichas).
        assert_ne!(
            topidle_vote_url("pokeafk-445391").unwrap(),
            topidle_vote_url("idledex").unwrap()
        );
    }

    #[test]
    fn known_topidle_hosts_all_produce_valid_vote_urls() {
        for (host, slug, _) in KNOWN_TOPIDLE_HOSTS {
            assert!(
                topidle_vote_url(slug).is_ok(),
                "slug inválido para {host}: {slug}"
            );
            assert_eq!(
                known_topidle_game_for_host(host, None).map(|(s, _)| s),
                Some(*slug)
            );
        }
        assert_eq!(
            known_topidle_game_for_host("www.pokeafk.io", None).map(|(s, _)| s),
            Some("pokeafk-445391")
        );
        assert_eq!(
            known_topidle_game_for_host("custom-host.example", Some("poke idle world"))
                .map(|(s, _)| s),
            Some("poke-idle-world")
        );
    }

    #[test]
    fn topidle_account_data_store_uuids_are_deterministic_and_isolated() {
        let acc1 = Uuid::new_v4();
        let acc2 = Uuid::new_v4();
        let store1a = topidle_data_store_uuid_for_account(acc1);
        let store1b = topidle_data_store_uuid_for_account(acc1);
        let store2 = topidle_data_store_uuid_for_account(acc2);
        assert_eq!(store1a, store1b);
        assert_ne!(store1a, store2);
        assert_ne!(store1a, acc1);
        assert_ne!(store2, acc2);
    }

    #[test]
    fn vote_url_carries_only_the_game_identifier() {
        let url = Url::parse(&topidle_vote_url("pokeafk-445391").unwrap()).unwrap();
        let params: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(params, vec![("votar".to_string(), "1".to_string())]);
        assert_eq!(url.path(), "/jogo/pokeafk-445391");
        assert!(url.username().is_empty() && url.password().is_none());
        assert!(url.fragment().is_none());
    }

    #[test]
    fn rejects_slugs_that_could_change_the_link() {
        for bad in [
            "",
            "-jogo",
            "jogo-",
            "Jogo",
            "jogo/../admin",
            "jogo?votar=1&playerIdentifier=nick",
            "jogo#x",
            "jogo%2f",
            "jogo novo",
            "jogo.1",
            "jogó",
            &"a".repeat(MAX_TOPIDLE_SLUG_CHARS + 1),
        ] {
            assert!(
                matches!(topidle_vote_url(bad), Err(TopIdleLinkError::InvalidSlug(_))),
                "slug '{bad}' deveria ser rejeitado"
            );
        }
        assert!(topidle_vote_url(&"a".repeat(MAX_TOPIDLE_SLUG_CHARS)).is_ok());
    }

    #[test]
    fn accepts_only_the_official_ranking_and_vote_links() {
        assert_eq!(
            validate_topidle_link(TOPIDLE_RANKING_URL).unwrap(),
            TOPIDLE_RANKING_URL
        );
        // Forma canônica: esquema e host normalizados pelo parser.
        assert_eq!(
            validate_topidle_link("HTTPS://TopIdle.com/jogo/idledex?votar=1").unwrap(),
            "https://topidle.com/jogo/idledex?votar=1"
        );
    }

    #[test]
    fn rejects_invalid_scheme_and_host() {
        let cases = [
            (
                "http://topidle.com/jogo/idledex?votar=1",
                TopIdleLinkError::NotHttps,
            ),
            ("javascript:alert(1)", TopIdleLinkError::NotHttps),
            ("file:///jogo/idledex", TopIdleLinkError::NotHttps),
            (
                "https://www.topidle.com/jogo/idledex?votar=1",
                TopIdleLinkError::NotOfficialHost,
            ),
            (
                "https://topidle.com.evil.example/jogo/idledex?votar=1",
                TopIdleLinkError::NotOfficialHost,
            ),
            (
                "https://evil.example/jogo/idledex?votar=1",
                TopIdleLinkError::NotOfficialHost,
            ),
            (
                "https://topidle.com@evil.example/jogo/idledex?votar=1",
                TopIdleLinkError::EmbeddedCredentials,
            ),
            (
                "https://user:pass@topidle.com/jogo/idledex?votar=1",
                TopIdleLinkError::EmbeddedCredentials,
            ),
            (
                "https://topidle.com:8443/jogo/idledex?votar=1",
                TopIdleLinkError::UnexpectedPort,
            ),
            ("topidle.com/jogo/idledex", TopIdleLinkError::Malformed),
            (
                " https://topidle.com/jogos-idle-lancados",
                TopIdleLinkError::Malformed,
            ),
        ];
        for (raw, expected) in cases {
            assert_eq!(validate_topidle_link(raw), Err(expected), "{raw}");
        }
    }

    #[test]
    fn rejects_account_or_user_data_in_the_link() {
        for raw in [
            "https://topidle.com/jogo/idledex?votar=1&playerIdentifier=nick",
            "https://topidle.com/jogo/idledex?playerIdentifier=nick&votar=1",
            "https://topidle.com/jogo/idledex?votar=1&email=a%40b.com",
            "https://topidle.com/jogo/idledex?votar=1&device=mac",
            "https://topidle.com/jogo/idledex?votar=2",
            "https://topidle.com/jogo/idledex",
            "https://topidle.com/jogos-idle-lancados?votar=1",
            "https://topidle.com/jogos-idle-lancados?account=123",
        ] {
            assert_eq!(
                validate_topidle_link(raw),
                Err(TopIdleLinkError::UnexpectedQuery),
                "{raw}"
            );
        }
        assert_eq!(
            validate_topidle_link("https://topidle.com/jogo/idledex?votar=1#perfil"),
            Err(TopIdleLinkError::UnexpectedFragment)
        );
        for raw in [
            "https://topidle.com/",
            "https://topidle.com/jogo/",
            "https://topidle.com/jogo/idledex/perfil?votar=1",
            "https://topidle.com/jogo/IdleDex?votar=1",
            "https://topidle.com/integracao.html",
            "https://topidle.com/conta/123",
        ] {
            assert_eq!(
                validate_topidle_link(raw),
                Err(TopIdleLinkError::UnexpectedPath),
                "{raw}"
            );
        }
    }

    #[test]
    fn panel_navigation_allows_topidle_and_its_login_providers() {
        for url in [
            TOPIDLE_RANKING_URL,
            "https://topidle.com/jogo/idledex?votar=1",
            "https://topidle.com/",
            "https://topidle.com/conta?aba=votos#x",
            "https://TOPIDLE.com./jogos-idle-lancados",
            "https://topidle.com/api/auth/discord/start?next=%2Fjogo%2Fidledex",
            "https://topidle.com/api/auth/discord/callback?code=abc&state=xyz",
            "https://discord.com/oauth2/authorize?response_type=code&scope=identify+email",
            "https://discord.com/login?redirect_to=%2Foauth2%2Fauthorize",
            "https://accounts.google.com/gsi/select?client_id=x",
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=x",
            "https://accounts.google.com:443/v3/signin/identifier",
        ] {
            assert!(is_allowed_topidle_panel_navigation(url), "{url}");
        }
    }

    #[test]
    fn panel_navigation_sends_everything_else_to_the_browser() {
        for url in [
            // Esquema, credenciais e porta.
            "http://topidle.com/",
            "http://discord.com/oauth2/authorize",
            "https://topidle.com:8443/",
            "https://u:p@topidle.com/",
            "https://topidle.com@evil.example/",
            "javascript:alert(1)",
            "about:blank",
            "data:text/html,oi",
            "file:///etc/passwd",
            "not a url",
            // Parecidos e subdomínios fora da lista exata.
            "https://www.topidle.com/",
            "https://topidle.com.evil.example/",
            "https://evil-topidle.com/",
            "https://discord.com.evil.example/oauth2/authorize",
            "https://www.discord.com/oauth2/authorize",
            "https://discord.gg/idledex",
            "https://cdn.discordapp.com/x.png",
            "https://google.com/",
            "https://mail.google.com/",
            "https://accounts.google.com.evil.example/",
            // Links externos das páginas do TopIdle.
            "https://www.youtube.com/watch?v=x",
            "https://store.steampowered.com/app/1",
            "https://idledex.com/",
            "https://wa.me/?text=oi",
            "https://x.com/topidle",
        ] {
            assert!(!is_allowed_topidle_panel_navigation(url), "{url}");
        }
    }

    #[test]
    fn vote_pill_counts_down_and_becomes_ready() {
        let label = |now| VoteStatus::at(Some(0), now).label();
        assert_eq!(VoteStatus::at(None, 5), VoteStatus::Ready);
        assert_eq!(label(0), "Voto ativo · 12 h");
        assert_eq!(label(-500), "Voto ativo · 12 h");
        assert_eq!(label(6 * 3_600), "Voto ativo · 6 h");
        assert_eq!(label(11 * 3_600), "Voto ativo · 1 h");
        assert_eq!(label(11 * 3_600 + 900), "Voto ativo · 45 min");
        assert_eq!(label(12 * 3_600 - 1), "Voto ativo · 1 min");
        assert_eq!(label(12 * 3_600), "Votar");
    }

    #[test]
    fn vote_ready_fires_once_per_cycle() {
        let end = VOTE_REMINDER_COOLDOWN_SECS;
        let fired: Vec<i64> = (end - 45..end + 60)
            .step_by(15)
            .filter(|now| vote_became_ready(Some(0), now - 15, *now))
            .collect();
        assert_eq!(fired, [end]);
        // Mac em repouso: o primeiro tique depois da pausa ainda avisa.
        assert!(vote_became_ready(Some(0), end - 100, end + 9_000));
        assert!(!vote_became_ready(None, 0, end));
    }
}
