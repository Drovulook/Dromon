//! Marching Cubes : tables de Bourke communes, et maillage d'une grille dense (objets).
//! Le mailleur du terrain (`terrain_generation/mesh/`) a le sien, lié à `DensityField`
//! (matériaux, Transvoxel, coutures).

pub(crate) mod dense;
pub(crate) mod gpu_tables;
pub(crate) mod tables;
