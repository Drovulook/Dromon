//! Assets générés sur GPU depuis des recettes Slang de l'app (`<app>/dev_res/<générateur>/`).
//! `common/` est partagé ; chaque générateur a son harnais, ses passes et sa sortie.

mod common;
pub(super) mod objgen;
pub(super) mod texgen;
