use crate::app::engine::terrain_generation::generation::material::MATERIAL_AIR;

/// Matériaux gardés par point. 3 suffisent (un point est rarement à cheval sur plus
/// de 3 frontières), et le fragment shader lira 3 sommets × 3 matériaux.
pub const VOXEL_MATERIALS: usize = 3;

/// Poids en dessous duquel un matériau est ignoré à la quantification (résidus
/// flottants des `overlay`, entrées vides).
const MIN_WEIGHT: f64 = 1e-4;

/// Composition d'un point de terrain : jusqu'à [`VOXEL_MATERIALS`] **matériaux**
/// dominants mélangés, poids de somme 255. Produit par le pipeline de matériaux (cf.
/// `generation::material::evaluate`), porté par les sommets du terrain.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Voxel {
    pub materials: [u16; VOXEL_MATERIALS],
    pub weights: [u8; VOXEL_MATERIALS],
}

impl Voxel {
    /// Descripteur « air » (aucun matériau, poids nuls).
    pub const AIR: Voxel = Voxel {
        materials: [MATERIAL_AIR; VOXEL_MATERIALS],
        weights: [0; VOXEL_MATERIALS],
    };

    /// Un seul matériau, à 100 %.
    pub fn solid(material: u16) -> Voxel {
        let mut voxel = Voxel::AIR;
        voxel.materials[0] = material;
        voxel.weights[0] = 255;
        voxel
    }

    /// Quantifie des poids bruts (≥ 0, somme quelconque, IDs distincts) : les
    /// [`VOXEL_MATERIALS`] plus forts, renormalisés, poids `u8` de somme exacte 255.
    /// Tous négligeables → air. Tableau par valeur : trié sur place, sans allocation.
    pub fn from_weights<const N: usize>(mut entries: [(u16, f64); N]) -> Voxel {
        entries.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        let kept = entries
            .iter()
            .take(VOXEL_MATERIALS)
            .take_while(|e| e.1 > MIN_WEIGHT)
            .count();
        let entries = &entries[..kept];

        let mut voxel = Voxel::AIR;
        if kept == 0 {
            return voxel;
        }
        let total: f64 = entries.iter().map(|e| e.1).sum();

        // Le dernier canal reçoit le **reste** (255 − somme des précédents) pour un
        // total exact malgré les arrondis (sinon la couleur serait délavée).
        let mut assigned = 0u16;
        for (ch, &(id, w)) in entries.iter().enumerate() {
            let q = if ch + 1 == kept {
                255u16.saturating_sub(assigned)
            } else {
                ((w / total) * 255.0).round() as u16
            };
            voxel.materials[ch] = id;
            voxel.weights[ch] = q.min(255) as u8;
            assigned += q;
        }
        voxel
    }
}

impl Default for Voxel {
    fn default() -> Self {
        Voxel::AIR
    }
}
