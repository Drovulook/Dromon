//! Tables du Marching Cubes compactées pour les compute shaders (~2 Ko), déduites de
//! [`tables`](super::tables) : une seule source pour les mailleurs CPU et GPU.

use super::tables::{TRI_TABLE, edge_owners};
use bytemuck::{Pod, Zeroable};

/// Entrées de 4 bits par `u32` : un numéro d'arête (0..11) y tient.
const ENTRIES_PER_WORD: usize = 8;
/// Entrée qui porte le nombre de triangles. Libre : un cas a 5 triangles au plus, soit 15
/// arêtes, et la seizième entrée de [`TRI_TABLE`] vaut toujours -1.
const TRIANGLE_COUNT_ENTRY: usize = 15;

/// ⚠ Disposition synchronisée avec `terrain/lib/marching_cubes_tables.slang`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuMarchingCubesTables {
    /// Par index de cas : 16 entrées de 4 bits, la première dans les bits de poids faible.
    /// 0 à 14 : arêtes des triangles, par triplets (0 au-delà du dernier) ; 15 : nombre de
    /// triangles, pour réserver leurs index avant de les écrire.
    case_triangles: [[u32; 2]; 256],
    /// Par arête locale : bits 0 à 2, décalage x, y, z du nœud propriétaire ; bits 3 et 4,
    /// axe (cf. [`edge_owners`]).
    edge_owners: [u32; 12],
}

impl GpuMarchingCubesTables {
    pub fn new() -> GpuMarchingCubesTables {
        GpuMarchingCubesTables {
            case_triangles: TRI_TABLE.map(|edges| pack_case(&edges)),
            edge_owners: edge_owners()
                .map(|([x, y, z], axis)| (x | y << 1 | z << 2 | axis << 3) as u32),
        }
    }
}

/// Une ligne de [`TRI_TABLE`] → 16 entrées de 4 bits.
fn pack_case(edges: &[i8; 16]) -> [u32; 2] {
    let mut words = [0u32; 2];
    let mut set = |entry: usize, value: u32| {
        words[entry / ENTRIES_PER_WORD] |= value << (4 * (entry % ENTRIES_PER_WORD));
    };
    let mut edge_count = 0;
    for (entry, &edge) in edges.iter().take_while(|&&edge| edge >= 0).enumerate() {
        set(entry, edge as u32);
        edge_count += 1;
    }
    set(TRIANGLE_COUNT_ENTRY, edge_count / 3);
    words
}
