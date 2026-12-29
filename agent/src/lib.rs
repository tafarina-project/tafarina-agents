//! Agent d'inventaire de Tafarina (CFG-63, ADR-0034) : relève l'inventaire du poste et l'envoie à
//! Tafarina, en HTTPS sortant. Il appelle, il n'écoute jamais, et ne lit aucune donnée d'utilisateur.

pub mod api;
pub mod config;
pub mod identity;
pub mod inventory;
pub mod journal;
pub mod report;
pub mod runner;
pub mod schedule;
pub mod service;
pub mod tls;
