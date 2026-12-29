// Sommet du terrain tel que l'écrit le mailleur GPU. Relu ensuite comme vertex buffer par
// `rendering/terrain.slang`, attribut par attribut.
//
// ⚠ Synchronisé avec `TerrainVertex` (render_resources/terrain_vertex.rs) : 28 octets, mêmes
// champs, même ordre. Les champs Rust de 8 et 16 bits sont regroupés ici en mots de 4 octets,
// le premier dans les bits de poids faible.
#pragma once

struct TerrainVertex {
  // Repère monde (voxels). Trois `float` : un `float3` s'alignerait sur 16 octets et
  // porterait le sommet à 32.
  float posX;
  float posY;
  float posZ;
  // Octaédrique, 2 × 16 bits signés (cf. `decodeOctahedral`).
  uint normal;
  // 3 IDs de 8 bits, puis le rôle de couture (8 bits de poids fort).
  uint materialIdsAndSeamRole;
  // 2 poids de 8 bits (le troisième s'en déduit : somme = 255), puis le décalage de
  // morphing (`f16`, 16 bits de poids fort).
  uint weightsAndMorphOffset;
  // Octaédrique, comme `normal`.
  uint morphNormal;
};
