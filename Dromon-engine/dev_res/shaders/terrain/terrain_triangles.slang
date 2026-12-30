// Triangles du Marching Cubes : relie les sommets de `terrain_vertices.slang`, cellule par
// cellule, dans les blocs actifs. Quatrième passe du maillage sur GPU.
//
// Dispatch indirect : un groupe par bloc actif, un thread par cellule du bloc.
#include "terrain/lib/chunk_blocks.slang"
#include "terrain/lib/marching_cubes_tables.slang"

// ⚠ = capacité côté Rust (triangle_compute_pass.rs). 6 par sommet possible : une surface
// triangulée a environ deux triangles par sommet. `indexCount` peut la dépasser : le chunk est
// alors incomplet et ne doit pas être dessiné. Provisoire, comme `MAX_VERTICES`.
static const uint MAX_INDICES = 393216;

// ⚠ Push constants et bindings synchronisés avec triangle_compute_pass.rs.
[[vk::push_constant]]
ConstantBuffer<ChunkPushConstants> chunk;

// Grilles de hauteurs, marge comprise. À lire par `density`.
[[vk::binding(0, 0)]] StructuredBuffer<float> heights;
// Un seul élément. `indexCount` réserve la place des triangles.
[[vk::binding(1, 0)]] RWStructuredBuffer<ChunkMeshCounters> counters;
// Numéro → position du bloc (`unpackBlock`).
[[vk::binding(2, 0)]] StructuredBuffer<uint> activeBlocks;
// Position (`blockIndex`) → numéro du bloc : pour les arêtes possédées par un bloc voisin.
[[vk::binding(3, 0)]] StructuredBuffer<uint> blockSlots;
// Arête (`edgeIndex`) → indice de son sommet. ⚠ Valable pour les arêtes traversées seulement.
[[vk::binding(4, 0)]] StructuredBuffer<uint> edgeVertices;
// Un seul élément.
[[vk::binding(5, 0)]] StructuredBuffer<GpuMarchingCubesTables> marchingCubesTables;
// Indices de sommets, par triplets, comptés depuis le premier sommet du **chunk**.
[[vk::binding(6, 0)]] RWStructuredBuffer<uint> indices;

// Indice du sommet posé sur l'arête `edge` (0 à 11) de la cellule `cell`, ou `NO_VERTEX`.
// L'arête doit être traversée par la surface.
uint edgeVertex(int3 cell, uint edge) {
  int3 nodeOffset;
  int axis;
  edgeOwner(marchingCubesTables, edge, nodeOffset, axis);

  // Aux bords du bloc, ce nœud peut appartenir au bloc suivant.
  int3 ownerNode = cell + nodeOffset;
  uint slot = blockSlots[blockIndex(chunk, ownerNode / BLOCK_SIZE)];
  // Bloc ignoré faute de place (`MAX_BLOCKS`) : ses sommets n'existent pas.
  if (slot == NO_BLOCK) return NO_VERTEX;
  return edgeVertices[edgeIndex(slot, ownerNode % BLOCK_SIZE, axis)];
}

// `group.x` : numéro du bloc actif. `cellInBlock` : cellule, comptée depuis le coin du bloc.
[shader("compute")]
[numthreads(BLOCK_SIZE, BLOCK_SIZE, BLOCK_SIZE)]
void terrainTrianglesMain(uint3 group: SV_GroupID, uint3 cellInBlock: SV_GroupThreadID) {
  uint slot = group.x;
  // Un groupe est lancé par bloc **compté**, même au-delà de la capacité d'`activeBlocks`.
  if (slot >= MAX_BLOCKS) return;

  int3 cell = unpackBlock(activeBlocks[slot]) * BLOCK_SIZE + int3(cellInBlock);
  // `>=` et non `>` comme pour les sommets : les nœuds du bord haut ne nomment pas de cellule.
  if (any(cell.xy >= chunk.cellsPerSide)) return;

  // Bit posé = coin **vide** : c'est ce qui oriente les triangles face avant vers le vide.
  uint cellCase = 0;
  for (int corner = 0; corner < 8; corner++) {
    if (!isSolid(density(heights, chunk, cell + CELL_CORNERS[corner]))) {
      cellCase |= 1u << corner;
    }
  }

  uint count = triangleCount(marchingCubesTables, cellCase);
  if (count == 0) return;

  // Une seule réservation pour toute la cellule : ses triangles restent groupés.
  uint firstIndex;
  InterlockedAdd(counters[0].indexCount, 3 * count, firstIndex);
  // Plus de place : rien d'écrit, mais compté pour que le débordement se voie.
  if (firstIndex + 3 * count > MAX_INDICES) return;

  for (uint triangleIndex = 0; triangleIndex < count; triangleIndex++) {
    uint3 edges = triangleEdges(marchingCubesTables, cellCase, triangleIndex);
    uint triangleStart = firstIndex + 3 * triangleIndex;
    indices[triangleStart] = edgeVertex(cell, edges.x);
    indices[triangleStart + 1] = edgeVertex(cell, edges.y);
    indices[triangleStart + 2] = edgeVertex(cell, edges.z);
  }
}
