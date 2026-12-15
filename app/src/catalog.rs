//! Catálogo curado de jogos consumido de `GET /api/v1/catalog` (serviço do hub).
//!
//! O formato espelha `server/src/catalog.rs`. O app valida de novo o que recebe
//! (fronteira de confiança): a URL oficial passa pela mesma política das abas
//! ([`validate_game_url`]) antes de ser exibida ou usada em **Adicionar conta**.
//! O identificador TopIdle (`topidle_slug`) passa pela regra de
//! [`crate::topidle`], que monta o link oficial de votação.
//! Campos novos que o servidor venha a publicar são ignorados, e um status de
//! compatibilidade desconhecido vira [`CompatibilityStatus::Unknown`], para que
//! versões antigas do app continuem lendo catálogos novos.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::hub_client::HubApiError;
use crate::model::NewTabPrefill;
use crate::topidle::{topidle_vote_url, validate_topidle_slug};
use crate::url_policy::validate_game_url;

const MAX_VERSION_CHARS: usize = 64;
const MAX_ID_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 80;
const MAX_CATEGORY_CHARS: usize = 40;
const MAX_NOTES_CHARS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub version: String,
    pub games: Vec<CatalogGame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogGame {
    pub id: String,
    pub name: String,
    pub category: String,
    /// URL oficial do jogo (`https://`), usada no fluxo de nova aba.
    pub url: String,
    pub compatibility: Compatibility,
    /// Identificador do jogo no TopIdle; `None` quando não há vínculo
    /// confirmado (a ficha não oferece **Votar no TopIdle**).
    #[serde(default)]
    pub topidle_slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compatibility {
    pub status: CompatibilityStatus,
    /// Data `AAAA-MM-DD` do último teste no Mac; ausente quando não testado.
    pub tested_at: Option<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatibilityStatus {
    Compativel,
    ComRestricoes,
    Incompativel,
    NaoTestado,
    /// Status publicado por uma versão mais nova do servidor.
    #[serde(other)]
    Unknown,
}

impl CompatibilityStatus {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Compativel => "Compatível",
            Self::ComRestricoes => "Compatível com restrições",
            Self::Incompativel => "Incompatível",
            Self::NaoTestado => "Não testado",
            Self::Unknown => "Compatibilidade não informada",
        }
    }
}

impl Compatibility {
    /// Linha curta exibida na ficha: status e data do teste no Mac.
    pub fn summary(&self) -> String {
        match &self.tested_at {
            Some(date) => format!(
                "{} · testado em {}",
                self.status.display_label(),
                format_iso_date_br(date)
            ),
            None => self.status.display_label().to_string(),
        }
    }
}

impl Catalog {
    /// Lê e valida um corpo JSON do catálogo (resposta do serviço ou cache local).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let catalog: Catalog =
            serde_json::from_str(raw).map_err(|err| format!("catálogo JSON inválido: {err}"))?;
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("catálogo validado é sempre serializável")
    }

    fn validate(&self) -> Result<(), String> {
        validate_text("version", &self.version, MAX_VERSION_CHARS)?;
        if self.games.is_empty() {
            return Err("catálogo inválido: a lista de jogos está vazia".to_string());
        }
        let mut ids = HashSet::new();
        for game in &self.games {
            game.validate()
                .map_err(|err| format!("catálogo inválido: jogo '{}': {err}", game.id))?;
            if !ids.insert(game.id.as_str()) {
                return Err(format!("catálogo inválido: id duplicado '{}'", game.id));
            }
        }
        Ok(())
    }
}

/// Ações oferecidas por uma ficha do catálogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogCardActions {
    /// **Adicionar conta**: formulário normal de nova aba preenchido.
    pub add_account: NewTabPrefill,
    /// **Votar no TopIdle**: link oficial do jogo; ausente sem vínculo.
    pub topidle_vote_url: Option<String>,
}

impl CatalogGame {
    pub fn card_actions(&self) -> CatalogCardActions {
        CatalogCardActions {
            add_account: self.new_tab_prefill(),
            topidle_vote_url: self.topidle_vote_url(),
        }
    }

    /// Link oficial de votação deste jogo no TopIdle, só com o identificador
    /// do jogo (ver [`crate::topidle`]); `None` quando não há vínculo.
    pub fn topidle_vote_url(&self) -> Option<String> {
        topidle_vote_url(self.topidle_slug.as_deref()?).ok()
    }

    /// **Adicionar conta** segue o fluxo normal de nova aba com a URL oficial:
    /// o formulário chega preenchido e a criação passa por
    /// [`crate::hub::HubManager::open_new_tab`], que aplica o limite por jogo.
    pub fn new_tab_prefill(&self) -> NewTabPrefill {
        NewTabPrefill {
            url: self.url.clone(),
            game_name: self.name.clone(),
        }
    }

    fn validate(&self) -> Result<(), String> {
        validate_text("id", &self.id, MAX_ID_CHARS)?;
        validate_text("name", &self.name, MAX_NAME_CHARS)?;
        validate_text("category", &self.category, MAX_CATEGORY_CHARS)?;
        validate_game_url(&self.url).map_err(|err| format!("url: {err}"))?;
        if let Some(slug) = &self.topidle_slug {
            validate_topidle_slug(slug).map_err(|err| format!("topidle_slug: {err}"))?;
        }
        if let Some(date) = &self.compatibility.tested_at {
            if !is_iso_date(date) {
                return Err(format!("tested_at inválido '{date}'"));
            }
        }
        if self.compatibility.notes.chars().count() > MAX_NOTES_CHARS
            || self.compatibility.notes.chars().any(char::is_control)
        {
            return Err("notes inválido".to_string());
        }
        Ok(())
    }
}

fn validate_text(field: &str, value: &str, max_chars: usize) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!("{field} é obrigatório"));
    }
    if value.chars().count() > max_chars {
        return Err(format!("{field} excede {max_chars} caracteres"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{field} contém caracteres de controle"));
    }
    Ok(())
}

fn is_iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(idx, b)| match idx {
            4 | 7 => *b == b'-',
            _ => b.is_ascii_digit(),
        })
}

/// `2026-12-13` -> `13/12/2026`; devolve o texto original se não for uma data ISO.
pub fn format_iso_date_br(value: &str) -> String {
    if is_iso_date(value) {
        format!("{}/{}/{}", &value[8..10], &value[5..7], &value[0..4])
    } else {
        value.to_string()
    }
}

/// Tempo decorrido em linguagem curta (`agora`, `há 5 min`, `há 3 h`, `há 2 dias`),
/// sem depender do fuso horário do Mac.
pub fn format_elapsed_since(ts: i64, now: i64) -> String {
    let secs = now.saturating_sub(ts).max(0);
    match secs {
        0..=59 => "agora".to_string(),
        60..=3_599 => format!("há {} min", secs / 60),
        3_600..=86_399 => format!("há {} h", secs / 3_600),
        86_400..=172_799 => "há 1 dia".to_string(),
        _ => format!("há {} dias", secs / 86_400),
    }
}

/// Resultado de uma consulta HTTP ao catálogo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogFetch {
    /// `200 OK` com um catálogo válido e o `ETag` publicado (se houver).
    Updated {
        catalog: Catalog,
        etag: Option<String>,
    },
    /// `304 Not Modified`: a cópia local continua sendo a versão publicada.
    NotModified,
}

/// Classifica a resposta de `GET /api/v1/catalog`. Qualquer resposta que não
/// seja um catálogo válido (`200`) ou `304` conta como indisponibilidade: o app
/// mantém a última lista armazenada.
pub fn classify_catalog_response(
    status: u16,
    body: &str,
    etag: Option<&str>,
) -> Result<CatalogFetch, HubApiError> {
    match status {
        200 => {
            let catalog = Catalog::parse(body).map_err(HubApiError::Unavailable)?;
            let etag = etag
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .map(str::to_string);
            Ok(CatalogFetch::Updated { catalog, etag })
        }
        304 => Ok(CatalogFetch::NotModified),
        other => Err(HubApiError::Unavailable(format!(
            "servidor retornou HTTP {other} ao consultar o catálogo"
        ))),
    }
}

/// Última versão do catálogo guardada no SQLite local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogSnapshot {
    pub catalog: Catalog,
    pub etag: Option<String>,
    /// Quando esta versão foi recebida (`200`).
    pub fetched_at: i64,
    /// Última confirmação do serviço (`200` ou `304`).
    pub checked_at: i64,
}

/// Situação da lista exibida após uma tentativa de atualização.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogFreshness {
    /// O serviço respondeu agora (`200` ou `304`).
    Current,
    /// O serviço falhou; a lista exibida (se houver) é a última armazenada.
    Unavailable { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogRefresh {
    pub snapshot: Option<CatalogSnapshot>,
    pub freshness: CatalogFreshness,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Mesmo conteúdo publicado por `server/assets/catalog.json` (parte 1/2).
    pub(crate) const SERVER_CATALOG_JSON: &str = r#"{
      "version": "2026-12-15.1",
      "games": [
        {
          "id": "evolve-idle",
          "name": "Evolve Idle",
          "category": "Incremental",
          "url": "https://pmotschmann.github.io/Evolve/",
          "compatibility": {
            "status": "compativel",
            "tested_at": "2026-12-13",
            "notes": "4 sessões simultâneas em perfis isolados."
          },
          "topidle_slug": null
        },
        {
          "id": "trimps",
          "name": "Trimps",
          "category": "Incremental",
          "url": "https://trimps.github.io/",
          "compatibility": {
            "status": "compativel",
            "tested_at": "2026-12-13",
            "notes": "4 sessões simultâneas em perfis isolados."
          },
          "topidle_slug": null
        }
      ]
    }"#;

    #[test]
    fn parses_server_catalog_format() {
        let catalog = Catalog::parse(SERVER_CATALOG_JSON).unwrap();
        assert_eq!(catalog.version, "2026-12-15.1");
        assert_eq!(catalog.games.len(), 2);
        let evolve = &catalog.games[0];
        assert_eq!(evolve.id, "evolve-idle");
        assert_eq!(evolve.name, "Evolve Idle");
        assert_eq!(evolve.category, "Incremental");
        assert_eq!(evolve.url, "https://pmotschmann.github.io/Evolve/");
        assert_eq!(evolve.compatibility.status, CompatibilityStatus::Compativel);
        assert_eq!(
            evolve.compatibility.summary(),
            "Compatível · testado em 13/12/2026"
        );
        assert_eq!(evolve.topidle_slug, None);
    }

    #[test]
    fn round_trips_through_cache_serialization() {
        let catalog = Catalog::parse(SERVER_CATALOG_JSON).unwrap();
        assert_eq!(Catalog::parse(&catalog.to_json()).unwrap(), catalog);
    }

    #[test]
    fn tolerates_new_fields_and_unknown_status_from_newer_servers() {
        let raw = r#"{
            "version": "2027-01-01.1",
            "ranking_url": "https://topidle.com/jogos-idle-lancados",
            "games": [{
                "id": "novo",
                "name": "Jogo Novo",
                "category": "Clicker",
                "url": "https://novo.example.com/",
                "compatibility": {"status": "em_avaliacao", "tested_at": null, "notes": ""},
                "topidle_slug": "jogo-novo",
                "vote_url": "https://topidle.com/votar/jogo-novo"
            }]
        }"#;
        let catalog = Catalog::parse(raw).unwrap();
        let game = &catalog.games[0];
        assert_eq!(game.compatibility.status, CompatibilityStatus::Unknown);
        assert_eq!(
            game.compatibility.summary(),
            "Compatibilidade não informada"
        );
        assert_eq!(game.topidle_slug.as_deref(), Some("jogo-novo"));
    }

    #[test]
    fn linked_card_offers_vote_for_the_right_game() {
        let linked = SERVER_CATALOG_JSON.replacen(
            r#""topidle_slug": null"#,
            r#""topidle_slug": "evolve-idle-a1b2c3""#,
            1,
        );
        let catalog = Catalog::parse(&linked).unwrap();
        let evolve = catalog.games[0].card_actions();
        assert_eq!(
            evolve.topidle_vote_url.as_deref(),
            Some("https://topidle.com/jogo/evolve-idle-a1b2c3?votar=1")
        );
        assert_eq!(
            evolve.add_account.url,
            "https://pmotschmann.github.io/Evolve/"
        );
        // Ficha sem vínculo não oferece a ação, mas mantém Adicionar conta.
        let trimps = catalog.games[1].card_actions();
        assert_eq!(trimps.topidle_vote_url, None);
        assert_eq!(trimps.add_account.url, "https://trimps.github.io/");
    }

    #[test]
    fn published_catalog_without_links_shows_no_vote_action() {
        let catalog = Catalog::parse(SERVER_CATALOG_JSON).unwrap();
        for game in &catalog.games {
            assert_eq!(game.card_actions().topidle_vote_url, None, "{}", game.id);
        }
    }

    #[test]
    fn rejects_catalog_with_invalid_topidle_slug() {
        for bad in [
            "../admin",
            "jogo?playerIdentifier=nick",
            "https://evil.example/jogo",
            "Jogo",
            "",
        ] {
            let raw = SERVER_CATALOG_JSON.replacen(
                r#""topidle_slug": null"#,
                &format!(r#""topidle_slug": {}"#, serde_json::to_string(bad).unwrap()),
                1,
            );
            let err = Catalog::parse(&raw).unwrap_err();
            assert!(err.contains("topidle_slug"), "{bad}: {err}");
        }
    }

    #[test]
    fn rejects_catalogs_the_app_must_not_display() {
        let with_url = |url: &str| SERVER_CATALOG_JSON.replace("https://trimps.github.io/", url);
        for bad_url in [
            "http://trimps.github.io/",
            "javascript:alert(1)",
            "file:///etc/hosts",
            "https://user:pass@trimps.github.io/",
        ] {
            let err = Catalog::parse(&with_url(bad_url)).unwrap_err();
            assert!(err.contains("trimps"), "{bad_url}: {err}");
        }

        let empty = r#"{"version": "1", "games": []}"#;
        assert!(Catalog::parse(empty).unwrap_err().contains("vazia"));

        let duplicated = SERVER_CATALOG_JSON.replace("\"trimps\"", "\"evolve-idle\"");
        assert!(Catalog::parse(&duplicated)
            .unwrap_err()
            .contains("duplicado"));

        let blank_name = SERVER_CATALOG_JSON.replace("\"Trimps\"", "\"  \"");
        assert!(Catalog::parse(&blank_name).is_err());

        let bad_date = SERVER_CATALOG_JSON.replacen("2026-12-13", "13/12/2026", 1);
        assert!(Catalog::parse(&bad_date).unwrap_err().contains("tested_at"));

        assert!(Catalog::parse("<html>502 Bad Gateway</html>")
            .unwrap_err()
            .contains("JSON"));
        assert!(Catalog::parse(r#"{"games": []}"#).is_err());
    }

    #[test]
    fn classifies_ok_not_modified_and_failures() {
        match classify_catalog_response(200, SERVER_CATALOG_JSON, Some(" \"abc123\" ")).unwrap() {
            CatalogFetch::Updated { catalog, etag } => {
                assert_eq!(catalog.games.len(), 2);
                assert_eq!(etag.as_deref(), Some("\"abc123\""));
            }
            other => panic!("esperava Updated, obtido {other:?}"),
        }
        assert!(matches!(
            classify_catalog_response(200, SERVER_CATALOG_JSON, None).unwrap(),
            CatalogFetch::Updated { etag: None, .. }
        ));
        assert_eq!(
            classify_catalog_response(304, "", Some("\"abc123\"")).unwrap(),
            CatalogFetch::NotModified
        );

        for (status, body) in [
            (200, "<html>portal cativo</html>"),
            (500, "Internal Server Error"),
            (502, "Bad Gateway"),
            (404, "{\"error\":\"not_found\"}"),
            (429, "{\"error\":\"rate_limited\"}"),
        ] {
            assert!(
                matches!(
                    classify_catalog_response(status, body, None),
                    Err(HubApiError::Unavailable(_))
                ),
                "HTTP {status} deveria ser indisponibilidade"
            );
        }
    }

    #[test]
    fn formats_elapsed_time_without_timezone() {
        assert_eq!(format_elapsed_since(1_000, 1_030), "agora");
        assert_eq!(format_elapsed_since(1_000, 1_000 + 5 * 60), "há 5 min");
        assert_eq!(format_elapsed_since(0, 3 * 3_600 + 10), "há 3 h");
        assert_eq!(format_elapsed_since(0, 90_000), "há 1 dia");
        assert_eq!(format_elapsed_since(0, 3 * 86_400), "há 3 dias");
        // Relógio ajustado para trás não gera tempo negativo.
        assert_eq!(format_elapsed_since(2_000, 1_000), "agora");
    }

    #[test]
    fn formats_iso_dates_for_display() {
        assert_eq!(format_iso_date_br("2026-12-13"), "13/12/2026");
        assert_eq!(format_iso_date_br("ontem"), "ontem");
    }
}
