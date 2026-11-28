//! Altitude d'une colonne, carte macro + détail.
//!
//! `h = sea_level + profil(d) + w(2 − w) · mountain(x) + (1 − w) · hills_côte(d, x)`, avec
//! `hills_côte = fondu(d) · bosse(x) + fondu_creux(d) · creux(x)` (creux tenus loin de la
//! côte, cf. `HillsCoastParams`),
//! `d` (distance à la côte) et `w` (masque des chaînes) lus sur la carte macro en
//! bicubique (le bilinéaire plisserait le relief tous les `cell_size` voxels). On
//! mélange des **hauteurs**, pas des paramètres (cf. `Architecture/Generation-Monde.md`).

use noise::NoiseFn;

use super::WorldSampler;
use crate::app::engine::terrain_generation::generation::macro_map::coast_profile;
use crate::app::engine::terrain_generation::utils::smoothstep;

impl WorldSampler {
    /// Altitude continue (en voxels) à la colonne monde `(wx, wy)`.
    pub fn height(&self, wx: f64, wy: f64) -> f64 {
        let d = self.coast_distance(wx, wy);
        // Catmull-Rom déborde légèrement de [0, 1] au pied des chaînes.
        let w = (self.macro_map.mountains.sample_bicubic(wx, wy) as f64).clamp(0.0, 1.0);
        let mut h = self.sea_level + coast_profile(&self.coast, d);
        // `> 0.0`, pas `> ε` : un seuil créerait une marche de `ε × hauteur`. Saute le
        // fBm (le plus cher) en plaine, en mer, et les collines sur l'axe des chaînes.
        if w > 0.0 {
            // `w·(2 − w)` plutôt que `w` : le relief rugueux démarre plus tôt sur le
            // piémont (0,44 à w = 0,25) au lieu d'y faire une rampe lisse. Pente nulle
            // en w = 0, comme `w` (pas `√w` : pente infinie → pli au bord du piémont).
            h += w * (2.0 - w) * self.mountain.height(wx, wy);
        }
        // Collines seulement à terre et hors de l'axe des chaînes (le fBm est cher).
        if d > 0.0 && w < 1.0 {
            let p = &self.hills_coast;
            let hills = self.hills.height(wx, wy);
            // Séparation adoucie : un `max` net plisserait le terrain sur l'isoligne 0.
            let bump = smooth_max0(hills, HOLLOW_SMOOTH);
            let hollow_w = smoothstep(p.low_start, p.low_fade, d);
            h += (1.0 - w) * (self.coastal_bump(wx, wy, d, bump) + hollow_w * (hills - bump));
        }
        h
    }

    /// Bosse `bump` ≥ 0 raccordée à la côte (`d > 0`) : pente douce, ou falaise là
    /// où le bruit dépasse `cliff_threshold`.
    ///
    /// Falaise de hauteur `C` = marche de pente max `cliff_sharpness` (largeur
    /// `1,5 · C / sharpness`, la pente max d'un smoothstep étant 1,5 × hauteur/largeur),
    /// puis pente douce pour le reste `bump − C`. Raideur indépendante de `C` : en
    /// bord de zone, la falaise **rapetisse** sans s'adoucir. Sous `cliff_min_height`,
    /// pas de falaise : seule une bande étroite (`cliff_min_edge`) reste intermédiaire.
    ///
    /// Le plateau derrière une falaise dépasse la côte douce voisine de
    /// `C · (1 − gentle(d))` : une marche latérale qui s'enfonce jusqu'à `fade`. Près
    /// des zones de falaises, le fondu doux est donc raccourci à `cliff_plateau_fade`.
    fn coastal_bump(&self, wx: f64, wy: f64, d: f64, bump: f64) -> f64 {
        let p = &self.hills_coast;
        // Au-delà de la plus large falaise possible (C = bump) et des fondus doux, le
        // résultat ne dépend pas du bruit : on l'évite.
        if d >= p.fade.max(p.cliff_plateau_fade) && d >= 1.5 * bump / p.cliff_sharpness {
            return bump;
        }
        let f = p.cliff_frequency;
        let n = self.cliff_noise.get([wx * f, wy * f]);
        let t = p.cliff_threshold;
        // Proximité d'une zone de falaise : 1 dès le seuil, donc partout où une falaise
        // peut exister ; la bande large étale le changement de fondu le long de la côte.
        let near = smoothstep(t - p.cliff_near_spread, t, n);
        let fade = p.fade + (p.cliff_plateau_fade - p.fade) * near;
        let gentle = smoothstep(0.0, fade, d);
        let target = smoothstep(t, t + p.cliff_edge, n) * bump;
        let m = p.cliff_min_height;
        let gate = if m > 0.0 { smoothstep(p.cliff_min_edge * m, m, target) } else { 1.0 };
        let cliff = target * gate;
        if cliff <= 0.0 {
            return bump * gentle;
        }
        let width = 1.5 * cliff / p.cliff_sharpness;
        cliff * smoothstep(0.0, width, d) + (bump - cliff) * gentle
    }
}

/// Largeur (voxels) de l'arrondi bosse/creux autour de `hills = 0`.
const HOLLOW_SMOOTH: f64 = 30.0;

/// `max(x, 0)` adouci sur `|x| < k` (smooth max polynomial d'Inigo Quilez) : pente
/// continue, au prix d'un surplus de `k/4` en `x = 0`. Toujours ≥ `x`, donc
/// `x − smooth_max0(x)` ≤ 0.
fn smooth_max0(x: f64, k: f64) -> f64 {
    let t = (k - x.abs()).max(0.0) / k;
    x.max(0.0) + t * t * k * 0.25
}
