//! Módulo dedicado da Central pokeAFK (`pokeafk.io`).
//!
//! Fase 3: modelos de domínio, ponte estritamente passiva + sanitizador de diagnóstico e
//! Radar do Mercado + alertas Shiny.
//! Fase 4: motor de cálculo (`engine.rs`), catálogo de 386 espécies (`species_catalog.rs`),
//! efetividade de 19 tipos e 25 naturezas (`types_chart.rs`) e Farm XP/Analisador (`analyzer.rs`).

pub mod analyzer;
pub mod bridge;
pub mod engine;
pub mod models;
pub mod monitor;
pub mod radar;
pub mod species_catalog;
pub mod types_chart;

/// Nome do `WKScriptMessageHandler` usado pela UI embarcada da Central pokeAFK (`hub.js`).
pub const POKEAFK_UI_HANDLER_NAME: &str = "idleHubPokeAfkUi";

/// Nome do `WKScriptMessageHandler` usado pelo motor headless da Central pokeAFK (`engine_inject.js`).
pub const POKEAFK_ENGINE_HANDLER_NAME: &str = "idleHubPokeAfkEngine";
