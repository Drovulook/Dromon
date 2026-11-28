//! `world_detail.ron` : le détail calculé à la demande.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::config::ConfigFile;

/// `world_detail.ron` : paramètres du détail calculé à la demande. Hauteur d'une
/// colonne : `sea_level + profil(d) + w(2 − w) · mountain + (1 − w) · hills_côte(d)`
/// (cf. `HillsCoastParams`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldDetailConfig {
    /// Relief des chaînes, pondéré par le masque macro `w`.
    pub mountain: HeightParams,
    /// Collines des plaines, pondérées par `1 − w`. Peuvent être négatives : les
    /// creux sont écartés de la côte par `hills_coast.low_*`.
    pub hills: HeightParams,
    /// Raccord des collines à la côte : pente douce ou falaise.
    pub hills_coast: HillsCoastParams,
}

/// Raccord des collines à la côte. Les **bosses** (part > 0) montent soit en pente
/// douce (`fade`), soit en falaise (`cliff_*`) là où un bruit basse fréquence dépasse
/// `cliff_threshold`. Les **creux** (part < 0) n'apparaissent qu'au-delà de
/// `low_start` : sinon le terrain passerait sous la mer et les falaises descendraient.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HillsCoastParams {
    /// Les bosses s'effacent à la côte et atteignent leur plein à cette distance
    /// (voxels). Pente max ≈ 1,5 · hauteur / `fade`.
    pub fade: f64,
    /// Pente max d'une falaise (hauteur / largeur : 2 ≈ 63°, 5 ≈ 79°), quelle que soit
    /// sa hauteur. En bord de zone, la falaise garde sa raideur et perd de la hauteur.
    pub cliff_sharpness: f64,
    /// Hauteur (voxels) sous laquelle une falaise n'est pas tracée (côte douce) ;
    /// 0 = toutes les falaises.
    pub cliff_min_height: f64,
    /// ∈ [0, 1[ : la falaise passe de 0 à pleine hauteur quand la hauteur visée va de
    /// `cliff_min_edge · cliff_min_height` à `cliff_min_height`. Proche de 1 = fin de
    /// falaise brutale (mur latéral) ; plus bas = courte falaise basse à chaque bout.
    pub cliff_min_edge: f64,
    /// Fondu doux (voxels) près des zones de falaises, à la place de `fade` : la côte
    /// voisine rejoint vite la hauteur du plateau (pas de marche latérale qui
    /// s'enfonce dans les terres).
    pub cliff_plateau_fade: f64,
    /// Largeur (unités de bruit) du bord d'une zone de falaise : la falaise visée y
    /// passe de 0 à toute la colline. Plus petit = falaises qui grandissent vite.
    pub cliff_edge: f64,
    /// Largeur (unités de bruit) de la bande, avant le seuil, où le fondu doux passe
    /// de `fade` à `cliff_plateau_fade`. Plus grand = transition plus étalée le long
    /// de la côte (0,3 ≈ 1 500 voxels pour `cliff_frequency` 0,0001).
    pub cliff_near_spread: f64,
    /// Fréquence du bruit qui place les zones de falaises (longueur d'onde `1/f`,
    /// ≫ `fade` pour que la transition reste douce le long de la côte).
    pub cliff_frequency: f64,
    /// Seuil du bruit (∈ ~`[-1, 1]`) au-dessus duquel la côte devient falaise. Plus
    /// haut = plus rare ; ≥ 1.0 = aucune falaise.
    pub cliff_threshold: f64,
    /// Bande côtière (voxels) sans creux : le terrain y reste au-dessus de la mer.
    pub low_start: f64,
    /// Distance (voxels) où les creux sont pleins. Au-delà, le terrain peut passer
    /// sous la mer (cuvette sèche, séparée de l'océan par la bande côtière).
    pub low_fade: f64,
}

impl Default for HillsCoastParams {
    fn default() -> Self {
        HillsCoastParams {
            fade: 500.0,
            cliff_sharpness: 5.0,
            cliff_min_height: 80.0,
            cliff_min_edge: 0.8,
            cliff_plateau_fade: 400.0,
            cliff_edge: 0.2,
            cliff_near_spread: 0.3,
            cliff_frequency: 0.0001,
            cliff_threshold: 1.0,
            low_start: 500.0,
            low_fade: 2500.0,
        }
    }
}

impl HillsCoastParams {
    fn validate(&self) -> Result<()> {
        ensure!(self.fade > 0.0, "hills_coast.fade doit être > 0");
        ensure!(self.cliff_sharpness > 0.0, "hills_coast.cliff_sharpness doit être > 0");
        ensure!(self.cliff_min_height >= 0.0, "hills_coast.cliff_min_height doit être ≥ 0");
        ensure!(
            (0.0..1.0).contains(&self.cliff_min_edge),
            "hills_coast.cliff_min_edge doit être dans [0, 1["
        );
        ensure!(self.cliff_plateau_fade > 0.0, "hills_coast.cliff_plateau_fade doit être > 0");
        ensure!(self.cliff_edge > 0.0, "hills_coast.cliff_edge doit être > 0");
        ensure!(self.cliff_near_spread > 0.0, "hills_coast.cliff_near_spread doit être > 0");
        ensure!(self.cliff_frequency > 0.0, "hills_coast.cliff_frequency doit être > 0");
        ensure!(self.low_start >= 0.0, "hills_coast.low_start doit être ≥ 0");
        ensure!(
            self.low_fade > self.low_start,
            "hills_coast.low_fade doit être > low_start"
        );
        Ok(())
    }
}

impl Default for WorldDetailConfig {
    fn default() -> Self {
        WorldDetailConfig {
            mountain: HeightParams::default(),
            hills: HeightParams::default(),
            hills_coast: HillsCoastParams::default(),
        }
    }
}

impl ConfigFile for WorldDetailConfig {
    const FILE_NAME: &'static str = "world_detail.ron";

    // HACK: il faudrait une macro qui envoie un message au CLI avant de planter
    fn validate(&self) -> Result<()> {
        self.mountain.validate("mountain")?;
        self.hills.validate("hills")?;
        self.hills_coast.validate()
    }
}

/// Paramètres d'un champ d'altitude (`HeightField`) : contrôle du fBm et de l'érosion.
/// Hauteur **relative** au relief macro : `base_height + amplitude · fBm`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HeightParams {
    /// Décalage du relief, en voxels (le bruit oscille autour).
    pub base_height: f64,
    /// Amplitude verticale totale du relief, en voxels.
    pub amplitude: f64,
    /// Fréquence de la **première** octave : plus petit = collines plus larges.
    pub frequency: f64,
    /// Nombre d'octaves (couches de détail superposées).
    pub octaves: usize,
    /// Multiplicateur de fréquence entre deux octaves (typiquement ~2.0).
    /// !!! ATTENTION : `lacunarity` doit être non-entière pour éviter un alignement des octaves
    pub lacunarity: f64,
    /// Multiplicateur d'amplitude entre deux octaves, dans `]0, 1[` (la
    /// « persistence » : ~0.5 donne un relief équilibré).
    pub gain: f64,
    /// Force de l'érosion `k`. `0.0` = fBm classique sans érosion ; plus grand =
    /// vallées plus creusées et crêtes plus marquées. Indépendante de `frequency`
    /// et de `amplitude` (gradient pris dans l'espace du bruit).
    pub erosion: f64,
    /// Mélange `[0, 1]` entre bruit doux et bruit « ridged ». `0.0` = collines
    /// arrondies (fBm classique) ; `1.0` = arêtes vives (`1 − |bruit|`), aspect
    /// montagne escarpée. Valeurs intermédiaires = entre les deux.
    pub ridge: f64,
    /// Aplatissement des basses terres `[0, 1]` (effet multifractal). `0.0` =
    /// même rugosité partout ; `1.0` = le détail fin et les arêtes ne sont ajoutés
    /// qu'en altitude, les vallées restent douces et peu pentues (plus réaliste).
    pub lowland_flatness: f64,
    /// Modulation du `ridge` par l'altitude `[0, 1]`. `0.0` = même mélange partout ;
    /// `1.0` = arêtes vives réservées aux hauteurs, vallées entièrement arrondies.
    /// L'amplitude du relief, elle, ne bouge pas (cf. `value_std` dans `height_field.rs`).
    pub ridge_altitude: f64,
    /// Arrondi des arêtes ridged, en unités de bruit (`0.0` = arête vive). Largeur
    /// en voxels = `ridge_smoothness / freq` : large aux grandes octaves (plus
    /// d'arête-lame kilométrique), négligeable aux fines. ~0.05.
    pub ridge_smoothness: f64,

    /// Fréquence de la carte de massifs. Longueur d'onde (`1/f`) de quelques fois
    /// celle de l'octave de base, mais inférieure à la taille du monde.
    pub massif_frequency: f64,
    /// Bande `smoothstep` appliquée au bruit de massifs (∈ ~`[-1, 1]`) : sous
    /// `massif_low` plaine, au-dessus de `massif_high` massif. Étroite = régions
    /// tranchées ; large = gradient mou.
    pub massif_low: f64,
    pub massif_high: f64,
    /// Facteur d'amplitude en plaine `[0, 1]`. `1.0` = carte de massifs désactivée.
    pub massif_min: f64,
    /// Fréquence du champ de déplacement du domain warping (~`frequency`).
    pub warp_frequency: f64,
    /// Déplacement maximal en voxels. `0.0` = warping désactivé. Trop fort (≫ la
    /// longueur d'onde de base) → aspect marbre tourbillonnant.
    pub warp_amplitude: f64,
}

impl Default for HeightParams {
    fn default() -> Self {
        HeightParams {
            base_height: 64.0,
            amplitude: 24.0,
            frequency: 0.02,
            octaves: 5,
            lacunarity: 2.5,
            gain: 0.5,
            erosion: 1.0,
            ridge: 0.0,
            lowland_flatness: 0.0,
            ridge_altitude: 0.0,
            ridge_smoothness: 0.0,
            massif_frequency: 0.002,
            massif_low: -0.1,
            massif_high: 0.2,
            massif_min: 1.0,
            warp_frequency: 0.02,
            warp_amplitude: 0.0,
        }
    }
}

impl HeightParams {
    fn validate(&self, name: &str) -> Result<()> {
        ensure!(self.octaves >= 1, "{name}.octaves doit être ≥ 1");
        ensure!(
            self.gain > 0.0 && self.gain < 1.0,
            "{name}.gain doit être dans ]0, 1["
        );
        // Lacunarité entière : les réseaux des octaves s'alignent (motifs répétés).
        ensure!(
            self.lacunarity.fract() != 0.0,
            "{name}.lacunarity doit être non entière (ici {})",
            self.lacunarity
        );
        Ok(())
    }
}
