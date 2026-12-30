// Tables du Marching Cubes, compactées par le CPU, et leur lecture. Numérotation des coins et
// des arêtes d'une cellule : marching_cubes/tables.rs.
//
// ⚠ Synchronisé avec `GpuMarchingCubesTables` (marching_cubes/gpu_tables.rs) : 2 096 octets.
#pragma once

// Entrées de 4 bits par `uint`.
static const uint ENTRIES_PER_WORD = 8;
// Entrée d'un cas qui porte son nombre de triangles.
static const uint TRIANGLE_COUNT_ENTRY = 15;

// Coins de la cellule, comptés depuis son nœud bas. ⚠ Même ordre que `CORNERS`
// (marching_cubes/tables.rs) : il donne le numéro de cas.
static const int3 CELL_CORNERS[8] = {
  int3(0, 0, 0), int3(1, 0, 0), int3(1, 1, 0), int3(0, 1, 0),
  int3(0, 0, 1), int3(1, 0, 1), int3(1, 1, 1), int3(0, 1, 1),
};

struct GpuMarchingCubesTables {
  // Par cas (bit i = coin i vide), 16 entrées de 4 bits : arêtes des triangles, par
  // triplets, puis le nombre de triangles.
  uint2 caseTriangles[256];
  // Par arête de la cellule : bits 0 à 2, décalage x, y, z du nœud qui la possède ; bits 3
  // et 4, axe.
  uint edgeOwners[12];
};

// Une des 16 entrées d'un cas. Outil des deux fonctions suivantes.
uint caseEntry(StructuredBuffer<GpuMarchingCubesTables> tables, uint cellCase, uint entry) {
  uint word = tables[0].caseTriangles[cellCase][entry / ENTRIES_PER_WORD];
  return (word >> (4 * (entry % ENTRIES_PER_WORD))) & 0xFu;
}

// Triangles du cas : 0 à 5.
uint triangleCount(StructuredBuffer<GpuMarchingCubesTables> tables, uint cellCase) {
  return caseEntry(tables, cellCase, TRIANGLE_COUNT_ENTRY);
}

// Les trois arêtes de la cellule (0 à 11) qui portent les sommets du triangle `triangleIndex`
// du cas (de 0 à `triangleCount − 1`), dans l'ordre d'enroulement.
uint3 triangleEdges(StructuredBuffer<GpuMarchingCubesTables> tables, uint cellCase,
                    uint triangleIndex) {
  uint first = 3 * triangleIndex;
  return uint3(caseEntry(tables, cellCase, first), caseEntry(tables, cellCase, first + 1),
               caseEntry(tables, cellCase, first + 2));
}

// Arête de la cellule → décalage (0 ou 1 par axe) du nœud qui la possède, depuis le nœud bas
// de la cellule, et axe de l'arête.
void edgeOwner(StructuredBuffer<GpuMarchingCubesTables> tables, uint edge, out int3 nodeOffset,
               out int axis) {
  uint packed = tables[0].edgeOwners[edge];
  nodeOffset = int3(packed & 1u, (packed >> 1) & 1u, (packed >> 2) & 1u);
  axis = int(packed >> 3);
}
