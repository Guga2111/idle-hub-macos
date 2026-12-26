//! Catálogo curado de jogos publicado em `GET /api/v1/catalog`.
//!
//! A fonte é o arquivo versionado `assets/catalog.json`, embutido no binário e
//! validado na inicialização: um catálogo inválido impede o servidor de subir.
//! A resposta é serializada uma única vez; o `ETag` é o SHA-256 desse corpo.

use std::collections::HashSet;

use axum::body::Bytes;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

const EMBEDDED_CATALOG_JSON: &str = include_str!("../assets/catalog.json");

const MAX_VERSION_CHARS: usize = 64;
const MAX_ID_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 80;
const MAX_CATEGORY_CHARS: usize = 40;
const MAX_URL_CHARS: usize = 2048;
const MAX_NOTES_CHARS: usize = 500;
const MAX_TOPIDLE_SLUG_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub version: String,
    pub games: Vec<CatalogGame>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogGame {
    /// Identificador estável (slug) usado pelo app para referenciar o jogo.
    pub id: String,
    pub name: String,
    pub category: String,
    /// URL oficial do jogo; sempre `https://`.
    pub url: String,
    pub compatibility: Compatibility,
    /// Identificador do jogo no TopIdle, quando houver vínculo.
    pub topidle_slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compatibility {
    pub status: CompatibilityStatus,
    /// Data do último teste no Mac; ausente somente quando `nao_testado`.
    pub tested_at: Option<NaiveDate>,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatibilityStatus {
    Compativel,
    ComRestricoes,
    Incompativel,
    NaoTestado,
}

impl Catalog {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let catalog: Catalog =
            serde_json::from_str(raw).map_err(|err| format!("catálogo JSON inválido: {err}"))?;
        catalog.validate()?;
        Ok(catalog)
    }

    fn validate(&self) -> Result<(), String> {
        validate_slug("version", &self.version, MAX_VERSION_CHARS, true)?;
        if self.games.is_empty() {
            return Err("catálogo inválido: a lista de jogos está vazia".to_string());
        }

        let mut ids = HashSet::new();
        let mut topidle_slugs = HashSet::new();
        for game in &self.games {
            game.validate()
                .map_err(|err| format!("catálogo inválido: jogo '{}': {err}", game.id))?;
            if !ids.insert(game.id.as_str()) {
                return Err(format!("catálogo inválido: id duplicado '{}'", game.id));
            }
            if let Some(slug) = &game.topidle_slug {
                if !topidle_slugs.insert(slug.as_str()) {
                    return Err(format!(
                        "catálogo inválido: topidle_slug duplicado '{slug}'"
                    ));
                }
            }
        }
        Ok(())
    }
}

impl CatalogGame {
    fn validate(&self) -> Result<(), String> {
        validate_slug("id", &self.id, MAX_ID_CHARS, false)?;
        validate_text("name", &self.name, MAX_NAME_CHARS, false)?;
        validate_text("category", &self.category, MAX_CATEGORY_CHARS, false)?;
        validate_https_url(&self.url)?;
        self.compatibility.validate()?;
        if let Some(slug) = &self.topidle_slug {
            validate_slug("topidle_slug", slug, MAX_TOPIDLE_SLUG_CHARS, false)?;
        }
        Ok(())
    }
}

impl Compatibility {
    fn validate(&self) -> Result<(), String> {
        let untested = self.status == CompatibilityStatus::NaoTestado;
        match (untested, self.tested_at.is_some()) {
            (true, true) => {
                return Err("tested_at deve ser nulo quando o status é nao_testado".to_string())
            }
            (false, false) => return Err("tested_at é obrigatório para jogos testados".to_string()),
            _ => {}
        }
        // Resultado de teste sem observação não tem evidência rastreável.
        validate_text("notes", &self.notes, MAX_NOTES_CHARS, untested)
    }
}

fn validate_text(
    field: &str,
    value: &str,
    max_chars: usize,
    allow_empty: bool,
) -> Result<(), String> {
    if value.trim() != value {
        return Err(format!("{field} não pode ter espaços nas bordas"));
    }
    if value.is_empty() && !allow_empty {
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

/// Slug ASCII minúsculo (`a-z`, `0-9`, `-`); `allow_dot` aceita também `.` (versões).
fn validate_slug(
    field: &str,
    value: &str,
    max_chars: usize,
    allow_dot: bool,
) -> Result<(), String> {
    let valid_chars = value.bytes().all(|b| {
        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || (allow_dot && b == b'.')
    });
    let valid_edges = value
        .bytes()
        .next()
        .zip(value.bytes().last())
        .is_some_and(|(first, last)| first.is_ascii_alphanumeric() && last.is_ascii_alphanumeric());
    if !valid_chars || !valid_edges || value.len() > max_chars {
        let extra = if allow_dot { ", ." } else { "" };
        return Err(format!(
            "{field} '{value}' deve ter até {max_chars} caracteres a-z, 0-9, -{extra} e começar/terminar com letra ou dígito"
        ));
    }
    Ok(())
}

fn validate_https_url(raw: &str) -> Result<(), String> {
    if raw.len() > MAX_URL_CHARS || raw.trim() != raw || raw.chars().any(char::is_control) {
        return Err(format!("url '{raw}' inválida"));
    }
    let parsed = Url::parse(raw).map_err(|_| format!("url '{raw}' malformada"))?;
    if parsed.scheme() != "https" {
        return Err(format!("url '{raw}' deve usar https://"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(format!("url '{raw}' não pode conter credenciais"));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(format!("url '{raw}' precisa de host"));
    }
    Ok(())
}

/// Catálogo validado e pronto para servir: corpo JSON canônico e `ETag` forte.
#[derive(Debug, Clone)]
pub struct PublishedCatalog {
    catalog: Catalog,
    body: Bytes,
    etag: String,
}

impl PublishedCatalog {
    pub fn embedded() -> Result<Self, String> {
        Self::from_json(EMBEDDED_CATALOG_JSON)
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        let catalog = Catalog::parse(raw)?;
        let body = serde_json::to_vec(&catalog)
            .map_err(|err| format!("falha ao serializar catálogo: {err}"))?;
        let etag = format!("\"{}\"", hex::encode(Sha256::digest(&body)));
        Ok(Self {
            catalog,
            body: Bytes::from(body),
            etag,
        })
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Corpo JSON servido; clonar é barato (referência compartilhada).
    pub fn body(&self) -> Bytes {
        self.body.clone()
    }

    /// `ETag` forte já entre aspas, derivado do conteúdo publicado.
    pub fn etag(&self) -> &str {
        &self.etag
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn valid_catalog() -> Value {
        json!({
            "version": "2026-12-15.1",
            "games": [
                {
                    "id": "jogo-testado",
                    "name": "Jogo Testado",
                    "category": "Incremental",
                    "url": "https://jogo.example/play",
                    "compatibility": {
                        "status": "compativel",
                        "tested_at": "2026-12-13",
                        "notes": "Validado com 4 sessões."
                    },
                    "topidle_slug": "jogo-testado"
                },
                {
                    "id": "jogo-novo",
                    "name": "Jogo Novo",
                    "category": "Clicker",
                    "url": "https://novo.example/",
                    "compatibility": {
                        "status": "nao_testado",
                        "tested_at": null,
                        "notes": ""
                    },
                    "topidle_slug": null
                }
            ]
        })
    }

    fn parse_value(value: &Value) -> Result<Catalog, String> {
        Catalog::parse(&value.to_string())
    }

    fn assert_rejected(value: Value, expected_fragment: &str) {
        let err = parse_value(&value).expect_err("catálogo deveria ser rejeitado");
        assert!(
            err.contains(expected_fragment),
            "erro '{err}' não contém '{expected_fragment}'"
        );
    }

    #[test]
    fn embedded_catalog_is_valid_and_has_only_documented_results() {
        let published = PublishedCatalog::embedded().expect("catálogo embutido deve ser válido");
        let catalog = published.catalog();
        let ids: Vec<&str> = catalog.games.iter().map(|g| g.id.as_str()).collect();
        assert_eq!(ids, ["evolve-idle", "trimps", "foliary", "pokeafk"]);
        for game in &catalog.games {
            assert!(game.url.starts_with("https://"));
        }

        // Vínculos TopIdle só com identificador conferido no ranking (#268).
        let linked: Vec<(&str, &str)> = catalog
            .games
            .iter()
            .filter_map(|g| Some((g.id.as_str(), g.topidle_slug.as_deref()?)))
            .collect();
        assert_eq!(linked, [("foliary", "foliary-a-colonia-ganha-vida-ba190b")]);

        // Sem teste no hub, o status não pode afirmar compatibilidade.
        let foliary = catalog.games.iter().find(|g| g.id == "foliary").unwrap();
        assert_eq!(foliary.url, "https://foliary.com.br/");
        assert_eq!(
            foliary.compatibility.status,
            CompatibilityStatus::NaoTestado
        );
        assert!(foliary.compatibility.tested_at.is_none());
    }

    #[test]
    fn accepts_valid_catalog_and_serializes_expected_shape() {
        let published = PublishedCatalog::from_json(&valid_catalog().to_string()).unwrap();
        let body: Value = serde_json::from_slice(&published.body()).unwrap();
        assert_eq!(body, valid_catalog());
    }

    #[test]
    fn etag_is_stable_and_tracks_content() {
        let a = PublishedCatalog::from_json(&valid_catalog().to_string()).unwrap();
        let b = PublishedCatalog::from_json(&valid_catalog().to_string()).unwrap();
        assert_eq!(a.etag(), b.etag());
        assert_eq!(a.etag().len(), 66);
        assert!(a.etag().starts_with('"') && a.etag().ends_with('"'));

        let mut changed = valid_catalog();
        changed["games"][0]["name"] = json!("Jogo Renomeado");
        let c = PublishedCatalog::from_json(&changed.to_string()).unwrap();
        assert_ne!(a.etag(), c.etag());
    }

    #[test]
    fn rejects_non_https_or_unsafe_urls() {
        for url in [
            "http://jogo.example/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://user:secret@jogo.example/",
            "jogo.example",
            " https://jogo.example/",
            "",
        ] {
            let mut value = valid_catalog();
            value["games"][0]["url"] = json!(url);
            assert_rejected(value, "url");
        }
    }

    #[test]
    fn rejects_inconsistent_compatibility() {
        let mut untested_with_date = valid_catalog();
        untested_with_date["games"][1]["compatibility"]["tested_at"] = json!("2026-12-13");
        assert_rejected(untested_with_date, "tested_at deve ser nulo");

        let mut tested_without_date = valid_catalog();
        tested_without_date["games"][0]["compatibility"]["tested_at"] = Value::Null;
        assert_rejected(tested_without_date, "tested_at é obrigatório");

        let mut tested_without_notes = valid_catalog();
        tested_without_notes["games"][0]["compatibility"]["notes"] = json!("");
        assert_rejected(tested_without_notes, "notes é obrigatório");

        let mut unknown_status = valid_catalog();
        unknown_status["games"][0]["compatibility"]["status"] = json!("talvez");
        assert_rejected(unknown_status, "JSON inválido");

        let mut bad_date = valid_catalog();
        bad_date["games"][0]["compatibility"]["tested_at"] = json!("13/12/2026");
        assert_rejected(bad_date, "JSON inválido");
    }

    #[test]
    fn rejects_bad_ids_duplicates_and_text() {
        let mut duplicate_id = valid_catalog();
        duplicate_id["games"][1]["id"] = json!("jogo-testado");
        assert_rejected(duplicate_id, "id duplicado");

        let mut duplicate_topidle = valid_catalog();
        duplicate_topidle["games"][1]["topidle_slug"] = json!("jogo-testado");
        assert_rejected(duplicate_topidle, "topidle_slug duplicado");

        for id in ["", "Maiusculo", "com espaco", "-borda", "borda-", "a.b"] {
            let mut value = valid_catalog();
            value["games"][0]["id"] = json!(id);
            assert_rejected(value, "id");
        }

        let mut bad_topidle = valid_catalog();
        bad_topidle["games"][0]["topidle_slug"] = json!("../x");
        assert_rejected(bad_topidle, "topidle_slug");

        let mut empty_name = valid_catalog();
        empty_name["games"][0]["name"] = json!("");
        assert_rejected(empty_name, "name é obrigatório");

        let mut control_char = valid_catalog();
        control_char["games"][0]["category"] = json!("Idle\u{0007}");
        assert_rejected(control_char, "caracteres de controle");

        let mut long_name = valid_catalog();
        long_name["games"][0]["name"] = json!("x".repeat(MAX_NAME_CHARS + 1));
        assert_rejected(long_name, "excede");
    }

    #[test]
    fn rejects_bad_structure() {
        assert_rejected(json!({"version": "1", "games": []}), "vazia");
        assert_rejected(
            json!({"version": "Versão 1", "games": valid_catalog()["games"]}),
            "version",
        );

        let mut unknown_field = valid_catalog();
        unknown_field["games"][0]["extra"] = json!(true);
        assert_rejected(unknown_field, "JSON inválido");

        let mut missing_field = valid_catalog();
        missing_field["games"][0]
            .as_object_mut()
            .unwrap()
            .remove("category");
        assert_rejected(missing_field, "JSON inválido");

        assert!(Catalog::parse("não é json").is_err());
    }
}
