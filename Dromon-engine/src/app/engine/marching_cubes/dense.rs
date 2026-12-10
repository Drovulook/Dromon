//! Marching Cubes sur une **grille dense** de densités (objets d'objgen).
//!
//! Déduplication sans `HashMap` : chaque arête appartient au nœud de son extrémité
//! basse et se nomme `(nœud, axe)`. Les index de sommets sont rangés dans un tableau
//! plat à **deux couches** de nœuds en z : les cubes de la couche `z` ne touchent que
//! les nœuds `z` et `z + 1`.

use super::tables::{CORNERS, EDGE_CORNERS, TRI_TABLE};
use glam::{UVec3, Vec3};

/// > 0 = matière, < 0 = vide (convention du terrain).
const ISO: f32 = 0.0;
const NO_VERTEX: u32 = u32::MAX;

/// Surface produite : un sommet par arête traversée (pas les nœuds de la grille).
/// Positions dans le repère de la grille, où le nœud `(i, j, k)` est en `(i, j, k)` :
/// l'appelant les convertit (`origin + step · p`). Triangles face avant vers le vide ;
/// normales = `−∇densité` normalisé.
#[derive(Default)]
pub(crate) struct SurfaceMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
}

/// Iso-surface de `values`, grille `dims` indexée `x + nx·(y + ny·z)`.
pub(crate) fn mesh_dense(values: &[f32], dims: UVec3) -> SurfaceMesh {
    let n = dims.to_array().map(|d| d as usize);
    assert_eq!(values.len(), n[0] * n[1] * n[2], "grille {dims} incohérente");
    let layer_len = 3 * n[0] * n[1];
    let mut mesher = DenseMesher {
        values,
        n,
        owners: edge_owners(),
        layers: [vec![NO_VERTEX; layer_len], vec![NO_VERTEX; layer_len]],
        mesh: SurfaceMesh::default(),
    };
    if n.iter().any(|&d| d < 2) {
        return mesher.mesh; // pas un seul cube
    }

    for z in 0..n[2] - 1 {
        // Couche de nœuds z + 1 : reprend le tableau de z − 1, dont plus aucun cube n'a
        // besoin.
        mesher.layers[(z + 1) & 1].fill(NO_VERTEX);
        for y in 0..n[1] - 1 {
            for x in 0..n[0] - 1 {
                mesher.cube([x, y, z]);
            }
        }
    }
    mesher.mesh.positions.shrink_to_fit();
    mesher.mesh.normals.shrink_to_fit();
    mesher.mesh.indices.shrink_to_fit();
    mesher.mesh
}

/// Arête locale `e` du cube → (décalage du nœud propriétaire, axe 0/1/2).
fn edge_owners() -> [([usize; 3], usize); 12] {
    std::array::from_fn(|e| {
        let [a, b] = EDGE_CORNERS[e];
        let (ca, cb) = (CORNERS[a], CORNERS[b]);
        let owner = std::array::from_fn(|i| ca[i].min(cb[i]) as usize);
        let axis = (0..3).find(|&i| ca[i] != cb[i]).expect("arête sans axe");
        (owner, axis)
    })
}

struct DenseMesher<'a> {
    values: &'a [f32],
    /// Nœuds par axe.
    n: [usize; 3],
    owners: [([usize; 3], usize); 12],
    /// Index de sommet par arête `3·(x + nx·y) + axe`, pour les nœuds de z pair / impair.
    layers: [Vec<u32>; 2],
    mesh: SurfaceMesh,
}

impl DenseMesher<'_> {
    #[inline]
    fn at(&self, p: [usize; 3]) -> f32 {
        self.values[p[0] + self.n[0] * (p[1] + self.n[1] * p[2])]
    }

    /// Triangles du cube de coin bas `base`.
    fn cube(&mut self, base: [usize; 3]) {
        // Bit posé = coin vide : avec cette convention, l'ordre de la table donne des
        // triangles face avant vers le vide (cf. tables.rs).
        let mut case = 0usize;
        for (i, c) in CORNERS.iter().enumerate() {
            let corner = std::array::from_fn(|a| base[a] + c[a] as usize);
            if self.at(corner) < ISO {
                case |= 1 << i;
            }
        }
        let tris = &TRI_TABLE[case];
        for tri in tris.chunks_exact(3).take_while(|t| t[0] >= 0) {
            for &e in tri {
                let index = self.edge_vertex(base, e as usize);
                self.mesh.indices.push(index);
            }
        }
    }

    /// Index du sommet de l'arête locale `e` du cube `base`, créé au premier passage.
    fn edge_vertex(&mut self, base: [usize; 3], e: usize) -> u32 {
        let (offset, axis) = self.owners[e];
        let lo: [usize; 3] = std::array::from_fn(|a| base[a] + offset[a]);
        let slot = 3 * (lo[0] + self.n[0] * lo[1]) + axis;
        let existing = self.layers[lo[2] & 1][slot];
        if existing != NO_VERTEX {
            return existing;
        }

        let mut hi = lo;
        hi[axis] += 1;
        // Arête traversée : un seul des deux nœuds est sous l'iso → dénominateur non nul.
        let (d_lo, d_hi) = (self.at(lo), self.at(hi));
        let t = (ISO - d_lo) / (d_hi - d_lo);
        let mut position = Vec3::from_array(lo.map(|c| c as f32));
        position[axis] += t;
        let normal = self
            .node_normal(lo)
            .lerp(self.node_normal(hi), t)
            .try_normalize()
            .unwrap_or(Vec3::Z);

        let index = self.mesh.positions.len() as u32;
        self.mesh.positions.push(position);
        self.mesh.normals.push(normal);
        self.layers[lo[2] & 1][slot] = index;
        index
    }

    /// `−∇densité` au nœud `p` (vers le vide), différences centrées ; décentrées au bord.
    fn node_normal(&self, p: [usize; 3]) -> Vec3 {
        let gradient: [f32; 3] = std::array::from_fn(|a| {
            let (mut lo, mut hi) = (p, p);
            lo[a] = p[a].saturating_sub(1);
            hi[a] = (p[a] + 1).min(self.n[a] - 1);
            (self.at(hi) - self.at(lo)) / (hi[a] - lo[a]) as f32
        });
        (-Vec3::from_array(gradient)).try_normalize().unwrap_or(Vec3::Z)
    }
}
