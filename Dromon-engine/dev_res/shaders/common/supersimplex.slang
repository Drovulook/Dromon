// SuperSimplex 2D identique à `noise::SuperSimplex` 0.9 (crate Rust, core/super_simplex.rs),
// plus son gradient analytique. Table de permutation : generation/permutation.rs.
// Vérifié contre la crate le 2026-12-21 : écart ~1e-6 près de l'origine, croissant avec
// la distance (arrondi `float` des coordonnées, ~3e-4 en moyenne à ±10 000).
//
// Principe : le plan est pavé de triangles (réseau simplexe). Chaque nœud du réseau porte
// un gradient pseudo-aléatoire ; le bruit en un point est la somme des contributions des
// nœuds proches, chacune = (gradient · vecteur nœud → point) × atténuation radiale.
#pragma once

// Changement d'espace (constantes de la crate). « Simplexe » : le réseau triangulaire est
// cisaillé en grille carrée, où `floor` trouve la cellule. « Réel » : l'espace d'origine.
static const float TO_SIMPLEX_2D = 0.366025403784439;  // (√3 − 1) / 2
static const float TO_REAL_2D = -0.211324865405187;    // (1/√3 − 1) / 2
// Ramène le maximum théorique du bruit à 1.
static const float NORM_2D = 1.0 / 0.05428295288661623;
static const float INV_SQRT2 = 0.70710678118654752;

// Les 4 nœuds qui peuvent contribuer, pour chacune des 8 régions d'une cellule
// (LATTICE_LOOKUP_2D de la crate). Par nœud :
// - LATTICE_NODE : décalage entier du nœud par rapport au coin de la cellule ;
// - LATTICE_TO_POINT : terme à ajouter à la position relative du point (espace réel)
//   pour obtenir le vecteur nœud → point. C'est −(position réelle du nœud), précalculé.
static const int2 LATTICE_NODE[32] = {
  int2(0, 0), int2(1, 1), int2(-1, 0), int2(0, -1),
  int2(0, 0), int2(1, 1), int2(0, 1), int2(1, 0),
  int2(0, 0), int2(1, 1), int2(1, 0), int2(0, -1),
  int2(0, 0), int2(1, 1), int2(2, 1), int2(1, 0),
  int2(0, 0), int2(1, 1), int2(-1, 0), int2(0, 1),
  int2(0, 0), int2(1, 1), int2(0, 1), int2(1, 2),
  int2(0, 0), int2(1, 1), int2(1, 0), int2(0, 1),
  int2(0, 0), int2(1, 1), int2(2, 1), int2(1, 2),
};
static const float2 LATTICE_TO_POINT[32] = {
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(0.788675134594813, -0.211324865405187), float2(-0.211324865405187, 0.788675134594813),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(0.211324865405187, -0.788675134594813), float2(-0.788675134594813, 0.211324865405187),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(-0.788675134594813, 0.211324865405187), float2(-0.211324865405187, 0.788675134594813),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(-1.366025403784439, -0.36602540378443904), float2(-0.788675134594813, 0.211324865405187),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(0.788675134594813, -0.211324865405187), float2(0.211324865405187, -0.788675134594813),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(0.211324865405187, -0.788675134594813), float2(-0.36602540378443904, -1.366025403784439),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(-0.788675134594813, 0.211324865405187), float2(0.211324865405187, -0.788675134594813),
  float2(0.0, 0.0), float2(-0.577350269189626, -0.577350269189626),
  float2(-1.366025403784439, -0.36602540378443904), float2(-0.36602540378443904, -1.366025403784439),
};

// Les 8 gradients possibles (grad2 de la crate) : 4 axes puis 4 diagonales.
static const float2 GRADIENTS_2D[8] = {
  float2(1.0, 0.0), float2(-1.0, 0.0), float2(0.0, 1.0), float2(0.0, -1.0),
  float2(INV_SQRT2, INV_SQRT2), float2(-INV_SQRT2, INV_SQRT2),
  float2(INV_SQRT2, -INV_SQRT2), float2(-INV_SQRT2, -INV_SQRT2),
};

// Hash d'un nœud, comme la crate : perm[perm[x & 255] ^ (y & 255)].
// `& 255` sur un int négatif garde les 8 bits bas (complément à deux), comme
// `isize & 0xff` en Rust : les coordonnées négatives ont le même bruit qu'en CPU.
uint latticeHash(StructuredBuffer<uint> permutations, uint permutationStart, int2 node) {
  uint first = permutations[permutationStart + uint(node.x & 255)];
  return permutations[permutationStart + (first ^ uint(node.y & 255))];
}

// Bruit en `pos` (espace bruit) : `.x` = valeur (≈ [-1, 1]), `.yz` = gradient (∂/∂x, ∂/∂y).
// `permutationStart` : indice du début de la table de la graine voulue dans
// `permutations` (256 entrées par graine, rangées bout à bout).
float3 superSimplex2(StructuredBuffer<uint> permutations, uint permutationStart, float2 pos) {
  // Espace réel → simplexe : coin entier de la cellule et position dans la cellule.
  float2 simplexPos = pos + (pos.x + pos.y) * TO_SIMPLEX_2D;
  int2 cellCorner = int2(floor(simplexPos));
  float2 inCell = simplexPos - float2(cellCorner);

  // Région de la cellule → groupe de 4 nœuds (mêmes tests que la crate, même ordre de
  // bits). `index` vaut un multiple de 4 entre 0 et 28.
  float region = floor(inCell.x + inCell.y);
  uint index = (region >= 1.0 ? 4u : 0u)
             | (inCell.x - inCell.y * 0.5 + 1.0 - region * 0.5 >= 1.0 ? 8u : 0u)
             | (inCell.y - inCell.x * 0.5 + 1.0 - region * 0.5 >= 1.0 ? 16u : 0u);

  // Position dans la cellule ramenée en espace réel. Le coin étant fixe dans la cellule,
  // sa dérivée par rapport à `pos` est l'identité : idem pour chaque vecteur nœud → point.
  float2 inCellReal = inCell + (inCell.x + inCell.y) * TO_REAL_2D;

  float value = 0.0;
  float2 gradient = float2(0.0);
  for (uint i = index; i < index + 4u; i++) {
    float2 nodeToPoint = inCellReal + LATTICE_TO_POINT[i];
    // Atténuation radiale : nulle au-delà de √(2/3) du nœud.
    float falloff = 2.0 / 3.0 - dot(nodeToPoint, nodeToPoint);
    if (falloff > 0.0) {
      uint hash = latticeHash(permutations, permutationStart, cellCorner + LATTICE_NODE[i]);
      float2 nodeGradient = GRADIENTS_2D[hash % 8u];
      float ramp = dot(nodeGradient, nodeToPoint);
      float falloff3 = falloff * falloff * falloff;
      // Contribution : falloff⁴ · ramp.
      value += falloff3 * falloff * ramp;
      // Sa dérivée, avec ∇falloff = −2·nodeToPoint et ∇ramp = nodeGradient :
      //   ∇[f⁴ · r] = f⁴ · g − 8 · f³ · r · nodeToPoint
      // Les deux termes s'annulent quand f → 0 : gradient continu (bruit C¹).
      gradient += falloff3 * (falloff * nodeGradient - 8.0 * ramp * nodeToPoint);
    }
  }
  return float3(value, gradient) * NORM_2D;
}
