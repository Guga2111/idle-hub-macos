//! Links de canais ao vivo da Twitch e da Kick para o painel de lives do hub.
//!
//! Toda decisão de confiança sobre o que o painel carrega passa por aqui:
//! - [`parse_live_channel_link`] aceita somente links HTTPS de hosts oficiais e
//!   normaliza o canal (minúsculas, sem query/fragmento);
//! - [`LiveChannel::page_url`] e [`LiveChannel::player_url`] constroem as URLs
//!   oficiais a partir do canal validado, nunca a partir do texto digitado;
//! - [`is_allowed_panel_navigation`] restringe navegações do quadro principal do
//!   painel ao domínio oficial do serviço carregado e aos hosts do login dele.

use std::fmt;

use url::{ParseError, Url};

use crate::url_policy::{normalized_host, secure_web_host, MAX_URL_LEN};

const TWITCH_CHANNEL_MAX_LEN: usize = 25;
const KICK_CHANNEL_MAX_LEN: usize = 40;

/// Páginas de um único segmento que não são canais (`twitch.tv/directory`, ...).
const TWITCH_RESERVED_PATHS: &[&str] = &[
    "broadcast",
    "directory",
    "downloads",
    "drops",
    "embed",
    "friends",
    "inventory",
    "jobs",
    "login",
    "logout",
    "messages",
    "moderator",
    "p",
    "payments",
    "popout",
    "prime",
    "search",
    "settings",
    "signup",
    "store",
    "subscriptions",
    "turbo",
    "u",
    "videos",
    "wallet",
];

const KICK_RESERVED_PATHS: &[&str] = &[
    "about",
    "api",
    "browse",
    "categories",
    "category",
    "clips",
    "community-guidelines",
    "dashboard",
    "dmca-policy",
    "following",
    "help",
    "login",
    "privacy-policy",
    "search",
    "settings",
    "signup",
    "subscriptions",
    "terms-of-service",
    "video",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiveService {
    Twitch,
    Kick,
}

impl LiveService {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Twitch => "Twitch",
            Self::Kick => "Kick",
        }
    }

    /// Domínio registrável oficial do serviço; subdomínios dele também são oficiais.
    fn official_domain(self) -> &'static str {
        match self {
            Self::Twitch => "twitch.tv",
            Self::Kick => "kick.com",
        }
    }

    /// Hosts aceitos no link informado pelo usuário.
    fn from_link_host(host: &str) -> Option<Self> {
        match host {
            "twitch.tv" | "www.twitch.tv" | "m.twitch.tv" | "player.twitch.tv" => {
                Some(Self::Twitch)
            }
            "kick.com" | "www.kick.com" | "player.kick.com" => Some(Self::Kick),
            _ => None,
        }
    }

    /// Hosts de terceiros que o login do serviço abre no quadro principal da
    /// página do canal (comparação exata, sem subdomínios). Levantados nos
    /// pacotes JavaScript públicos dos sites, sem logar:
    /// - Twitch: o login (usuário e senha, código por e-mail ou 2FA) é um diálogo
    ///   da própria `www.twitch.tv`, que fala com `passport.twitch.tv` e
    ///   `id.twitch.tv`, ambos do domínio oficial; não há login social na web.
    /// - Kick: além de e-mail e senha, o diálogo oferece Google e Apple. O botão
    ///   faz `POST /socialite/<google|apple>` e leva o quadro principal ao
    ///   `redirectUrl` devolvido (Laravel Socialite): `accounts.google.com` ou
    ///   `appleid.apple.com`, que voltam para `kick.com`.
    ///
    /// Captchas (Arkose da Twitch, Turnstile da Kick) são subquadros e seguem a
    /// política de origem do WebKit.
    fn login_hosts(self) -> &'static [&'static str] {
        match self {
            Self::Twitch => &[],
            Self::Kick => &["accounts.google.com", "appleid.apple.com"],
        }
    }

    fn owns_host(self, host: &str) -> bool {
        let domain = self.official_domain();
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.') && prefix.len() > 1)
    }

    fn is_valid_channel(self, channel: &str) -> bool {
        let max_len = match self {
            Self::Twitch => TWITCH_CHANNEL_MAX_LEN,
            Self::Kick => KICK_CHANNEL_MAX_LEN,
        };
        let reserved = match self {
            Self::Twitch => TWITCH_RESERVED_PATHS,
            Self::Kick => KICK_RESERVED_PATHS,
        };
        let allowed_char = |c: char| match self {
            Self::Twitch => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_',
            Self::Kick => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-',
        };
        !channel.is_empty()
            && channel.len() <= max_len
            && channel.chars().all(allowed_char)
            && channel
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            && !reserved.contains(&channel)
    }
}

/// Canal ao vivo validado. Só é construído por [`parse_live_channel_link`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveChannel {
    service: LiveService,
    channel: String,
}

impl LiveChannel {
    pub fn service(&self) -> LiveService {
        self.service
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    pub fn label(&self) -> String {
        format!("{} · {}", self.service.display_name(), self.channel)
    }

    /// Página oficial completa do canal, com o chat: a ação principal **Abrir
    /// canal** do painel e **Abrir no navegador** (ou ⌘+clique) carregam esta URL.
    pub fn page_url(&self) -> String {
        match self.service {
            LiveService::Twitch => format!("https://www.twitch.tv/{}", self.channel),
            LiveService::Kick => format!("https://kick.com/{}", self.channel),
        }
    }

    /// Só o player, carregado no painel após o clique em **Assistir**.
    ///
    /// - Twitch: player oficial no modo *popout* — a mesma URL que a própria
    ///   twitch.tv abre em "Player pop-out", com `parent=twitch.tv`.
    /// - Kick: player oficial de incorporação (`player.kick.com/<canal>`).
    ///
    /// O painel só chama esta URL após o clique em **Assistir**, que é o gesto do
    /// usuário que inicia a reprodução (por isso `autoplay=true` na Kick).
    pub fn player_url(&self) -> String {
        match self.service {
            LiveService::Twitch => format!(
                "https://player.twitch.tv/?channel={}&parent=twitch.tv&player=popout",
                self.channel
            ),
            LiveService::Kick => format!("https://player.kick.com/{}?autoplay=true", self.channel),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveLinkError {
    Empty,
    TooLong,
    InvalidFormat,
    InsecureHttp,
    UnsupportedScheme(String),
    EmbeddedCredentials,
    NonStandardPort,
    UnofficialHost(String),
    MissingChannel,
    InvalidChannel,
}

impl fmt::Display for LiveLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(
                f,
                "Informe o link de um canal da Twitch ou da Kick (ex.: https://www.twitch.tv/canal)."
            ),
            Self::TooLong => write!(
                f,
                "O link informado excede o limite de {MAX_URL_LEN} caracteres."
            ),
            Self::InvalidFormat => write!(
                f,
                "Link inválido. Informe o endereço do canal (ex.: https://kick.com/canal)."
            ),
            Self::InsecureHttp => write!(
                f,
                "Links HTTP não são permitidos. Use o endereço https:// do canal."
            ),
            Self::UnsupportedScheme(scheme) => write!(
                f,
                "O protocolo \"{scheme}://\" não é suportado. Use o endereço https:// do canal."
            ),
            Self::EmbeddedCredentials => write!(
                f,
                "Não inclua usuário ou senha no link do canal."
            ),
            Self::NonStandardPort => write!(
                f,
                "O link não pode indicar uma porta. Use o endereço oficial do canal."
            ),
            Self::UnofficialHost(host) => write!(
                f,
                "\"{host}\" não é um endereço oficial. Use links de twitch.tv ou kick.com."
            ),
            Self::MissingChannel => write!(
                f,
                "O link não aponta para um canal. Use o formato https://www.twitch.tv/canal ou https://kick.com/canal."
            ),
            Self::InvalidChannel => write!(
                f,
                "O nome do canal no link é inválido. Copie o link direto da página do canal."
            ),
        }
    }
}

impl std::error::Error for LiveLinkError {}

/// Valida e normaliza o link de um canal informado pelo usuário.
///
/// Aceita `https://` (ou o endereço sem protocolo, completado com `https://`) em
/// `twitch.tv`, `www.twitch.tv`, `m.twitch.tv`, `player.twitch.tv/?channel=`,
/// `kick.com`, `www.kick.com` e `player.kick.com`. O caminho precisa ser exatamente o
/// canal; query e fragmento são descartados.
pub fn parse_live_channel_link(raw: &str) -> Result<LiveChannel, LiveLinkError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(LiveLinkError::Empty);
    }
    if trimmed.len() > MAX_URL_LEN {
        return Err(LiveLinkError::TooLong);
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(LiveLinkError::InvalidFormat);
    }

    let parsed = match Url::parse(trimmed) {
        Ok(url) => url,
        Err(ParseError::RelativeUrlWithoutBase) => {
            Url::parse(&format!("https://{trimmed}")).map_err(|_| LiveLinkError::InvalidFormat)?
        }
        Err(_) => return Err(LiveLinkError::InvalidFormat),
    };

    match parsed.scheme() {
        "https" => {}
        "http" => return Err(LiveLinkError::InsecureHttp),
        other => return Err(LiveLinkError::UnsupportedScheme(other.to_string())),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(LiveLinkError::EmbeddedCredentials);
    }
    if parsed.port().is_some() {
        return Err(LiveLinkError::NonStandardPort);
    }

    let host = normalized_host(&parsed).ok_or(LiveLinkError::InvalidFormat)?;
    let Some(service) = LiveService::from_link_host(&host) else {
        return Err(LiveLinkError::UnofficialHost(host));
    };

    let raw_channel = if host == "player.twitch.tv" {
        if !path_segments(&parsed).is_empty() {
            return Err(LiveLinkError::MissingChannel);
        }
        parsed
            .query_pairs()
            .find(|(key, _)| key == "channel")
            .map(|(_, value)| value.into_owned())
            .ok_or(LiveLinkError::MissingChannel)?
    } else {
        match path_segments(&parsed).as_slice() {
            [] => return Err(LiveLinkError::MissingChannel),
            [single] => (*single).to_string(),
            _ => return Err(LiveLinkError::MissingChannel),
        }
    };

    let channel = raw_channel.to_ascii_lowercase();
    if !service.is_valid_channel(&channel) {
        return Err(LiveLinkError::InvalidChannel);
    }

    Ok(LiveChannel { service, channel })
}

/// Decide se o quadro principal do painel pode navegar para `url`.
///
/// Somente HTTPS na porta padrão, sem credenciais, no domínio oficial do serviço
/// carregado (incluindo subdomínios, como `player.kick.com` ou `id.twitch.tv`) ou
/// em um dos hosts do login dele ([`LiveService::login_hosts`]). O resto vai para o
/// navegador padrão (links do usuário) ou é bloqueado (redirecionamentos e scripts).
pub fn is_allowed_panel_navigation(service: LiveService, url: &str) -> bool {
    secure_web_host(url).is_some_and(|host| {
        service.owns_host(&host) || service.login_hosts().contains(&host.as_str())
    })
}

fn path_segments(url: &Url) -> Vec<&str> {
    url.path_segments()
        .map(|segments| segments.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> LiveChannel {
        parse_live_channel_link(raw).unwrap_or_else(|err| panic!("{raw}: {err}"))
    }

    #[test]
    fn parses_and_normalizes_twitch_channel_links() {
        for raw in [
            "https://www.twitch.tv/Gaules",
            "  https://twitch.tv/gaules/  ",
            "HTTPS://WWW.TWITCH.TV/gaules?sr=a#chat",
            "https://m.twitch.tv/gaules",
            "https://www.twitch.tv./gaules",
            "https://player.twitch.tv/?channel=Gaules&parent=example.com",
            "twitch.tv/gaules",
            "www.twitch.tv/gaules",
        ] {
            let channel = parse(raw);
            assert_eq!(channel.service(), LiveService::Twitch, "{raw}");
            assert_eq!(channel.channel(), "gaules", "{raw}");
        }
        assert_eq!(
            parse("https://twitch.tv/some_user_42").channel(),
            "some_user_42"
        );
    }

    #[test]
    fn parses_and_normalizes_kick_channel_links() {
        for raw in [
            "https://kick.com/Trainwreckstv",
            "https://www.kick.com/trainwreckstv/",
            "https://player.kick.com/trainwreckstv?autoplay=false&muted=true",
            "kick.com/trainwreckstv",
        ] {
            let channel = parse(raw);
            assert_eq!(channel.service(), LiveService::Kick, "{raw}");
            assert_eq!(channel.channel(), "trainwreckstv", "{raw}");
        }
        assert_eq!(
            parse("https://kick.com/some-user_1").channel(),
            "some-user_1"
        );
    }

    #[test]
    fn builds_official_player_and_page_urls() {
        let twitch = parse("https://twitch.tv/Gaules?foo=bar");
        assert_eq!(
            twitch.player_url(),
            "https://player.twitch.tv/?channel=gaules&parent=twitch.tv&player=popout"
        );
        assert_eq!(twitch.page_url(), "https://www.twitch.tv/gaules");
        assert_eq!(twitch.label(), "Twitch · gaules");

        let kick = parse("https://player.kick.com/XQC?muted=true");
        assert_eq!(
            kick.player_url(),
            "https://player.kick.com/xqc?autoplay=true"
        );
        assert_eq!(kick.page_url(), "https://kick.com/xqc");
        assert_eq!(kick.label(), "Kick · xqc");

        for channel in [&twitch, &kick] {
            for url in [channel.player_url(), channel.page_url()] {
                assert!(
                    is_allowed_panel_navigation(channel.service(), &url),
                    "{url}"
                );
            }
        }
    }

    #[test]
    fn rejects_unofficial_and_lookalike_hosts() {
        for (raw, host) in [
            (
                "https://twitch.tv.evil.example/gaules",
                "twitch.tv.evil.example",
            ),
            ("https://evil-twitch.tv/gaules", "evil-twitch.tv"),
            ("https://nottwitch.tv/gaules", "nottwitch.tv"),
            ("https://kick.com.evil.example/xqc", "kick.com.evil.example"),
            ("https://clips.twitch.tv/gaules", "clips.twitch.tv"),
            ("https://dashboard.twitch.tv/gaules", "dashboard.twitch.tv"),
            ("https://youtube.com/gaules", "youtube.com"),
            ("https://127.0.0.1/gaules", "127.0.0.1"),
        ] {
            assert_eq!(
                parse_live_channel_link(raw),
                Err(LiveLinkError::UnofficialHost(host.to_string())),
                "{raw}"
            );
        }
        // Homógrafo com "і" cirílico: o host vira punycode e não é oficial.
        assert!(matches!(
            parse_live_channel_link("https://tw\u{456}tch.tv/gaules"),
            Err(LiveLinkError::UnofficialHost(host)) if host.starts_with("xn--")
        ));
        let message = LiveLinkError::UnofficialHost("evil.example".into()).to_string();
        assert!(message.contains("twitch.tv") && message.contains("kick.com"));
    }

    #[test]
    fn rejects_insecure_schemes_credentials_and_ports() {
        assert_eq!(
            parse_live_channel_link("http://www.twitch.tv/gaules"),
            Err(LiveLinkError::InsecureHttp)
        );
        assert_eq!(
            parse_live_channel_link("javascript:alert(1)"),
            Err(LiveLinkError::UnsupportedScheme("javascript".into()))
        );
        assert_eq!(
            parse_live_channel_link("file:///etc/passwd"),
            Err(LiveLinkError::UnsupportedScheme("file".into()))
        );
        assert_eq!(
            parse_live_channel_link("https://user:pw@twitch.tv/gaules"),
            Err(LiveLinkError::EmbeddedCredentials)
        );
        assert_eq!(
            parse_live_channel_link("https://twitch.tv:8443/gaules"),
            Err(LiveLinkError::NonStandardPort)
        );
        assert_eq!(parse("https://twitch.tv:443/gaules").channel(), "gaules");
    }

    #[test]
    fn rejects_links_that_are_not_a_single_channel() {
        assert_eq!(parse_live_channel_link("   "), Err(LiveLinkError::Empty));
        assert_eq!(
            parse_live_channel_link(&format!("https://twitch.tv/{}", "a".repeat(MAX_URL_LEN))),
            Err(LiveLinkError::TooLong)
        );
        assert_eq!(
            parse_live_channel_link("https://twitch.tv/gau les"),
            Err(LiveLinkError::InvalidFormat)
        );
        assert_eq!(
            parse_live_channel_link("https://twitch.tv/gaules\n"),
            Ok(parse("https://twitch.tv/gaules"))
        );
        for raw in [
            "https://www.twitch.tv/",
            "https://www.twitch.tv/videos/123456",
            "https://www.twitch.tv/gaules/about",
            "https://player.twitch.tv/?video=v123",
            "https://player.twitch.tv/embed?channel=gaules",
            "https://kick.com",
            "https://kick.com/video/abc",
        ] {
            assert_eq!(
                parse_live_channel_link(raw),
                Err(LiveLinkError::MissingChannel),
                "{raw}"
            );
        }
        for raw in [
            "https://www.twitch.tv/directory",
            "https://www.twitch.tv/settings",
            "https://www.twitch.tv/has-hyphen",
            "https://www.twitch.tv/%3Cscript%3E",
            &format!("https://www.twitch.tv/{}", "a".repeat(26)),
            "https://kick.com/browse",
            "https://kick.com/-leading",
            "https://player.twitch.tv/?channel=",
        ] {
            assert_eq!(
                parse_live_channel_link(raw),
                Err(LiveLinkError::InvalidChannel),
                "{raw}"
            );
        }
    }

    #[test]
    fn panel_navigation_stays_on_the_loaded_service() {
        use LiveService::{Kick, Twitch};
        assert!(is_allowed_panel_navigation(
            Twitch,
            "https://www.twitch.tv/gaules"
        ));
        assert!(is_allowed_panel_navigation(
            Twitch,
            "https://id.twitch.tv/oauth2"
        ));
        assert!(is_allowed_panel_navigation(Twitch, "https://twitch.tv/"));
        assert!(is_allowed_panel_navigation(
            Kick,
            "https://player.kick.com/xqc"
        ));

        assert!(!is_allowed_panel_navigation(Twitch, "https://kick.com/xqc"));
        assert!(!is_allowed_panel_navigation(
            Kick,
            "https://www.twitch.tv/gaules"
        ));
        assert!(!is_allowed_panel_navigation(
            Twitch,
            "http://www.twitch.tv/gaules"
        ));
        assert!(!is_allowed_panel_navigation(
            Twitch,
            "https://twitch.tv.evil.example/"
        ));
        assert!(!is_allowed_panel_navigation(
            Twitch,
            "https://eviltwitch.tv/"
        ));
        assert!(!is_allowed_panel_navigation(Twitch, "https://.twitch.tv/"));
        assert!(!is_allowed_panel_navigation(
            Twitch,
            "https://twitch.tv:8443/"
        ));
        assert!(!is_allowed_panel_navigation(
            Twitch,
            "https://u:p@twitch.tv/"
        ));
        assert!(!is_allowed_panel_navigation(Kick, "about:blank"));
        assert!(!is_allowed_panel_navigation(Kick, "javascript:alert(1)"));
        assert!(!is_allowed_panel_navigation(Kick, "not a url"));
    }

    #[test]
    fn channel_page_is_built_from_the_validated_channel_only() {
        // Query, fragmento, caixa e o host do link (m., www., player.) não passam
        // para a página: ela é sempre a URL oficial do canal normalizado.
        for (raw, page) in [
            (
                "HTTPS://M.TWITCH.TV/Gaules?referrer=raid#chat",
                "https://www.twitch.tv/gaules",
            ),
            (
                "https://player.twitch.tv/?channel=gaules&parent=evil.example",
                "https://www.twitch.tv/gaules",
            ),
            ("twitch.tv/gaules/", "https://www.twitch.tv/gaules"),
            (
                "https://www.kick.com/XQC?redirect=https://evil.example",
                "https://kick.com/xqc",
            ),
            (
                "https://player.kick.com/xqc?autoplay=false",
                "https://kick.com/xqc",
            ),
        ] {
            let channel = parse(raw);
            assert_eq!(channel.page_url(), page, "{raw}");
            assert!(
                is_allowed_panel_navigation(channel.service(), &channel.page_url()),
                "{raw}"
            );
        }
    }

    #[test]
    fn kick_page_allows_only_its_login_providers() {
        use LiveService::{Kick, Twitch};
        for url in [
            "https://accounts.google.com/o/oauth2/auth?client_id=x&redirect_uri=https://kick.com/socialite/google/callback",
            "https://accounts.google.com/v3/signin/identifier?continue=x",
            "https://appleid.apple.com/auth/authorize?client_id=x&response_mode=form_post",
            "https://ACCOUNTS.GOOGLE.COM./o/oauth2/auth",
            "https://appleid.apple.com:443/auth/authorize",
        ] {
            assert!(is_allowed_panel_navigation(Kick, url), "{url}");
            // A Twitch não tem login social na web: os mesmos hosts vão para fora.
            assert!(!is_allowed_panel_navigation(Twitch, url), "{url}");
        }
        for url in [
            "http://accounts.google.com/o/oauth2/auth",
            "https://accounts.google.com:8443/o/oauth2/auth",
            "https://user@accounts.google.com/",
            "https://accounts.google.com.evil.example/",
            "https://evil.example/?next=https://accounts.google.com/",
            "https://kick.com@accounts.google.com.evil.example/",
            "https://mail.google.com/",
            "https://www.google.com/",
            "https://google.com/",
            "https://www.apple.com/",
            "https://idmsa.apple.com/",
            "https://evil-appleid.apple.com.example/",
            "https://www.facebook.com/dialog/oauth",
            "https://discord.com/oauth2/authorize",
            "https://www.youtube.com/watch?v=x",
            "https://x.com/kickstreaming",
            "https://discord.gg/kick",
        ] {
            assert!(!is_allowed_panel_navigation(Kick, url), "{url}");
            assert!(!is_allowed_panel_navigation(Twitch, url), "{url}");
        }
        // Login da Twitch fica no domínio oficial.
        for url in [
            "https://www.twitch.tv/login",
            "https://passport.twitch.tv/login",
            "https://id.twitch.tv/oauth2/authorize",
        ] {
            assert!(is_allowed_panel_navigation(Twitch, url), "{url}");
            assert!(!is_allowed_panel_navigation(Kick, url), "{url}");
        }
    }
}
