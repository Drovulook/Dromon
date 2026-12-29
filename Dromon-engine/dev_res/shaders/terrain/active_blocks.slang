// Blocs actifs : liste les blocs du chunk que la surface peut traverser, seuls traités par
// les passes suivantes. Deuxième passe du maillage sur GPU, après la grille de hauteurs.
//
// Un thread par **colonne** de blocs : le relief étant une hauteur par colonne, son min et
// son max servent à toutes les couches.
//
// ⚠ Avant la passe, `counters` doit valoir (0, 1, 1, 0, 0).
#include "terrain/lib/chunk_blocks.slang"

// 9 × 9 colonnes en L0 : un seul groupe pour tout le chunk. ⚠ = taille de groupe côté Rust.
static const uint WORKGROUP_SIZE = 9;

// ⚠ Push constants et bindings synchronisés avec block_compute_pass.rs.
[[vk::push_constant]]
ConstantBuffer<ChunkPushConstants> chunk;

// Grilles de hauteurs, marge comprise (`HeightComputePass`). À lire par `nodeHeight`.
[[vk::binding(0, 0)]] StructuredBuffer<float> heights;
// Un seul élément.
[[vk::binding(1, 0)]] RWStructuredBuffer<ChunkMeshCounters> counters;
// Numéro → position du bloc (`packBlock`).
[[vk::binding(2, 0)]] RWStructuredBuffer<uint> activeBlocks;
// Position (`blockIndex`) → numéro du bloc, ou `NO_BLOCK` : l'inverse d'`activeBlocks`.
[[vk::binding(3, 0)]] RWStructuredBuffer<uint> blockSlots;

// TODO: à modifier quand on rajoutera des grottes

[shader("compute")]
[numthreads(WORKGROUP_SIZE, WORKGROUP_SIZE, 1)]
void activeBlocksMain(uint3 id: SV_DispatchThreadID) {
  int2 column = int2(id.xy);
  // Moins de colonnes que de threads aux LOD grossiers.
  if (any(column >= chunk.blocksPerSide)) return;

  // Nœuds touchés par la colonne : les siens et les premiers de la suivante (`<=`), sans
  // sortir du chunk. Au moins un nœud : `firstNode` ne dépasse jamais `cellsPerSide`.
  int2 firstNode = column * BLOCK_SIZE;
  int2 lastNode = min(firstNode + BLOCK_SIZE, chunk.cellsPerSide);
  float minHeight = nodeHeight(heights, chunk, firstNode);
  float maxHeight = minHeight;
  for (int y = firstNode.y; y <= lastNode.y; y++) {
    for (int x = firstNode.x; x <= lastNode.x; x++) {
      float height = nodeHeight(heights, chunk, int2(x, y));
      minHeight = min(minHeight, height);
      maxHeight = max(maxHeight, height);
    }
  }

  for (int layer = 0; layer < chunk.blockLayers; layer++) {
    int3 block = int3(column, layer);
    uint slot = NO_BLOCK;
    if (blockMayContainSurface(chunk, minHeight, maxHeight, layer)) {
      // Atomique : chaque thread reçoit un numéro différent, dans un ordre quelconque.
      InterlockedAdd(counters[0].blockCount, 1u, slot);
      if (slot < MAX_BLOCKS) {
        activeBlocks[slot] = packBlock(block);
      } else {
        // Plus de place : bloc ignoré, mais compté pour que le débordement se voie.
        slot = NO_BLOCK;
      }
    }
    // Écrit pour tous les blocs : efface aussi ce qu'y a laissé le chunk précédent.
    blockSlots[blockIndex(chunk, block)] = slot;
  }
}
