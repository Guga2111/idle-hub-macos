//! Radar passivo do Mercado do pokeAFK: avaliação determinística de regras e deduplicação
//! por fingerprint de anúncio. Nunca compra nem atualiza o Mercado automaticamente.

use std::collections::HashSet;

use uuid::Uuid;

use super::models::{MarketListing, RadarRule};

#[derive(Debug, Clone, PartialEq)]
pub struct RadarMatch {
    pub account_id: Uuid,
    pub rule: RadarRule,
    pub listing: MarketListing,
    pub fingerprint: String,
}

/// Gera um fingerprint estável para deduplicar alertas repetidos do mesmo anúncio.
pub fn listing_fingerprint(listing: &MarketListing) -> String {
    let species = listing.species.trim().to_ascii_lowercase();
    let level = listing.level.map(|v| v.to_string()).unwrap_or_default();
    let iv = listing
        .iv_pct
        .map(|v| format!("{:.1}", v))
        .unwrap_or_default();
    let shiny = if listing.is_shiny { "1" } else { "0" };
    let pd = listing
        .price_pokedollars
        .map(|v| v.to_string())
        .unwrap_or_default();
    let gems = listing
        .price_gems
        .map(|v| v.to_string())
        .unwrap_or_default();
    let seller = listing
        .seller
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let id = listing
        .listing_id
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let canonical = format!("{id}|{species}|{level}|{iv}|{shiny}|{pd}|{gems}|{seller}");
    // FNV-1a 64-bit estável entre execuções (sem depender de RandomState do HashMap).
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in canonical.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{species}:{hash:016x}")
}

/// Verifica se um anúncio do Mercado satisfaz todos os critérios ativos de uma `RadarRule`.
pub fn rule_matches_listing(rule: &RadarRule, listing: &MarketListing) -> bool {
    if !rule.enabled {
        return false;
    }

    let filter = rule.species_filter.trim();
    if !filter.is_empty() {
        let species_lower = listing.species.trim().to_ascii_lowercase();
        let matched_any = filter
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .any(|part| species_lower.contains(&part.to_ascii_lowercase()));
        if !matched_any {
            return false;
        }
    }

    if rule.shiny_only && !listing.is_shiny {
        return false;
    }

    if let Some(min_iv) = rule.min_iv {
        match listing.iv_pct {
            Some(iv) if iv + 1e-6 >= min_iv => {}
            _ => return false,
        }
    }

    if let Some(min_level) = rule.min_level {
        match listing.level {
            Some(lvl) if lvl >= min_level => {}
            _ => return false,
        }
    }

    match (rule.max_price_pokedollars, rule.max_price_gems) {
        (Some(max_pd), Some(max_gems)) => {
            let pd_ok = listing.price_pokedollars.is_some_and(|p| p <= max_pd);
            let gems_ok = listing.price_gems.is_some_and(|g| g <= max_gems);
            if !pd_ok && !gems_ok {
                return false;
            }
        }
        (Some(max_pd), None) => match listing.price_pokedollars {
            Some(p) if p <= max_pd => {}
            _ => return false,
        },
        (None, Some(max_gems)) => match listing.price_gems {
            Some(g) if g <= max_gems => {}
            _ => return false,
        },
        (None, None) => {}
    }

    true
}

/// Avalia uma lista de anúncios observados contra todas as regras habilitadas, deduplicando
/// por `(rule.id, listing_fingerprint)` contra `recent_fingerprints`.
pub fn evaluate_listings(
    account_id: Uuid,
    listings: &[MarketListing],
    rules: &[RadarRule],
    recent_fingerprints: &mut HashSet<(Uuid, String)>,
) -> Vec<RadarMatch> {
    let mut matches = Vec::new();
    for listing in listings {
        let fp = listing_fingerprint(listing);
        for rule in rules {
            if !rule_matches_listing(rule, listing) {
                continue;
            }
            let dedup_key = (rule.id, fp.clone());
            if recent_fingerprints.contains(&dedup_key) {
                continue;
            }
            recent_fingerprints.insert(dedup_key);
            matches.push(RadarMatch {
                account_id,
                rule: rule.clone(),
                listing: listing.clone(),
                fingerprint: fp.clone(),
            });
        }
    }
    matches
}

/// Formata o preço de um anúncio para notificações e interface em pt-BR.
pub fn format_listing_price(price_pokedollars: Option<u64>, price_gems: Option<u64>) -> String {
    match (price_pokedollars, price_gems) {
        (Some(pd), Some(gems)) => format!(
            "₽ {} · {} gemas",
            format_u64_ptbr(pd),
            format_u64_ptbr(gems)
        ),
        (Some(pd), None) => format!("₽ {}", format_u64_ptbr(pd)),
        (None, Some(gems)) => format!("{} gemas", format_u64_ptbr(gems)),
        (None, None) => "preço não informado".to_string(),
    }
}

fn format_u64_ptbr(value: u64) -> String {
    let raw = value.to_string();
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() + raw.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(b as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rule() -> RadarRule {
        RadarRule {
            id: Uuid::new_v4(),
            name: "Shiny barato".to_string(),
            species_filter: "Charizard, Blastoise".to_string(),
            shiny_only: true,
            max_price_pokedollars: Some(500_000),
            max_price_gems: None,
            min_iv: Some(80.0),
            min_level: Some(100),
            enabled: true,
            created_at: 100,
            updated_at: 100,
        }
    }

    fn sample_listing() -> MarketListing {
        MarketListing {
            species: "Blastoise".to_string(),
            level: Some(120),
            iv_pct: Some(85.5),
            is_shiny: true,
            price_pokedollars: Some(450_000),
            price_gems: None,
            seller: Some("Ash".to_string()),
            listing_id: Some("lst-42".to_string()),
        }
    }

    #[test]
    fn matches_all_radar_rule_criteria_strictly() {
        let mut rule = sample_rule();
        let mut listing = sample_listing();

        assert!(rule_matches_listing(&rule, &listing));

        // Regra desabilitada nunca casa
        rule.enabled = false;
        assert!(!rule_matches_listing(&rule, &listing));
        rule.enabled = true;

        // Espécie fora do filtro
        listing.species = "Magikarp".to_string();
        assert!(!rule_matches_listing(&rule, &listing));
        listing.species = "Blastoise".to_string();

        // shiny_only bloqueia não-shiny
        listing.is_shiny = false;
        assert!(!rule_matches_listing(&rule, &listing));
        listing.is_shiny = true;

        // Preço em ₽ acima do limite
        listing.price_pokedollars = Some(500_001);
        assert!(!rule_matches_listing(&rule, &listing));
        listing.price_pokedollars = Some(450_000);

        // IV abaixo do mínimo
        listing.iv_pct = Some(79.9);
        assert!(!rule_matches_listing(&rule, &listing));
        listing.iv_pct = Some(85.5);

        // Nível abaixo do mínimo
        listing.level = Some(99);
        assert!(!rule_matches_listing(&rule, &listing));
        listing.level = Some(120);

        // Preço em gemas exclusivo
        let gems_rule = RadarRule {
            max_price_pokedollars: None,
            max_price_gems: Some(250),
            ..rule.clone()
        };
        assert!(!rule_matches_listing(&gems_rule, &listing));
        listing.price_gems = Some(200);
        assert!(rule_matches_listing(&gems_rule, &listing));
        listing.price_gems = Some(300);
        assert!(!rule_matches_listing(&gems_rule, &listing));

        // Ambos limites (₽ ou gemas): passa se qualquer moeda atender
        let either_rule = RadarRule {
            max_price_pokedollars: Some(100_000),
            max_price_gems: Some(300),
            ..rule
        };
        assert!(rule_matches_listing(&either_rule, &listing));
    }

    #[test]
    fn evaluates_and_deduplicates_by_fingerprint() {
        let acc = Uuid::new_v4();
        let rule = sample_rule();
        let listing = sample_listing();
        let fp1 = listing_fingerprint(&listing);
        let fp2 = listing_fingerprint(&listing);
        assert_eq!(fp1, fp2);

        let mut seen = HashSet::new();
        let first = evaluate_listings(
            acc,
            std::slice::from_ref(&listing),
            std::slice::from_ref(&rule),
            &mut seen,
        );
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].fingerprint, fp1);

        // Segunda avaliação do mesmo anúncio para a mesma regra é deduplicada
        let second = evaluate_listings(
            acc,
            std::slice::from_ref(&listing),
            std::slice::from_ref(&rule),
            &mut seen,
        );
        assert!(second.is_empty());

        // Preço formatado em pt-BR
        assert_eq!(format_listing_price(Some(1_250_000), None), "₽ 1.250.000");
        assert_eq!(format_listing_price(None, Some(1500)), "1.500 gemas");
        assert_eq!(
            format_listing_price(Some(50_000), Some(20)),
            "₽ 50.000 · 20 gemas"
        );
        assert_eq!(format_listing_price(None, None), "preço não informado");
    }
}
