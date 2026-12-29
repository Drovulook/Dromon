// Sommets du Marching Cubes : un par arête que la surface traverse, dans les blocs actifs.
// Troisième passe du maillage sur GPU, après les blocs actifs.
//
// Dispatch indirect : un groupe par bloc actif, un thread par nœud du bloc, qui traite les
// trois arêtes que ce nœud possède.
#include "terrain/lib/chunk_blocks.slang"
#include "terrain/lib/terrain_vertex.slang"

// ⚠ = capacité côté Rust (vertex_compute_pass.rs). `vertexCount` peut la dépasser : les
// sommets en trop ne sont pas écrits. Provisoire : à régler d'après les mesures.
static const uint MAX_VERTICES = 65536;

// ⚠ Push constants et bindings synchronisés avec vertex_compute_pass.rs.
[[vk::push_constant]]
ConstantBuffer<ChunkPushConstants> chunk;

// Grilles de hauteurs, marge comprise. À lire par `density`.
[[vk::binding(0, 0)]] StructuredBuffer<float> heights;
// Un seul élément. `vertexCount` numérote les sommets.
[[vk::binding(1, 0)]] RWStructuredBuffer<ChunkMeshCounters> counters;
// Numéro → position du bloc (`unpackBlock`).
[[vk::binding(2, 0)]] StructuredBuffer<uint> activeBlocks;
[[vk::binding(3, 0)]] RWStructuredBuffer<TerrainVertex> vertices;
// Arête (`edgeIndex`) → indice de son sommet dans `vertices`, ou `NO_VERTEX`.
// ⚠ Écrit seulement pour les arêtes traversées : ailleurs, valeurs d'un chunk précédent.
[[vk::binding(4, 0)]] RWStructuredBuffer<uint> edgeVertices;

// Sommet à `pos` (repère monde). TODO : normale et matériaux provisoires (étape 3).
TerrainVertex provisionalVertex(float3 pos) {
  TerrainVertex vertex;
  vertex.posX = pos.x;
  vertex.posY = pos.y;
  vertex.posZ = pos.z;
  // 0 = verticale vers le haut (centre du carré octaédrique).
  vertex.normal = 0;
  // Matériau 0, rôle de couture 0 (`SEAM_VERTEX_BODY`).
  vertex.materialIdsAndSeamRole = 0;
  // Tout le poids (255) sur le premier matériau, pas de morphing.
  vertex.weightsAndMorphOffset = 255;
  vertex.morphNormal = 0;
  return vertex;
}

// `group.x` : numéro du bloc actif. `nodeInBlock` : nœud, compté depuis le coin du bloc.
[shader("compute")]
[numthreads(BLOCK_SIZE, BLOCK_SIZE, BLOCK_SIZE)]
void terrainVerticesMain(uint3 group: SV_GroupID, uint3 nodeInBlock: SV_GroupThreadID) {
  uint slot = group.x;
  // Un groupe est lancé par bloc **compté**, même au-delà de la capacité d'`activeBlocks`.
  if (slot >= MAX_BLOCKS) return;

  int3 lowNode = unpackBlock(activeBlocks[slot]) * BLOCK_SIZE + int3(nodeInBlock);
  // Le dernier bloc de chaque côté déborde du chunk.
  if (any(lowNode.xy > chunk.cellsPerSide)) return;

  // En entiers, donc exact : deux chunks voisins posent les mêmes sommets sur leur bord.
  int3 lowNodeWorld = int3(chunk.originX, chunk.originY, 0) + chunk.step * lowNode;
  float lowDensity = density(heights, chunk, lowNode);

  for (int axis = 0; axis < 3; axis++) {
    int3 highNode = lowNode;
    highNode[axis] += 1;
    // Nœud du bord haut : son arête x (ou y) sort du chunk.
    if (any(highNode.xy > chunk.cellsPerSide)) continue;

    float highDensity = density(heights, chunk, highNode);
    if (isSolid(lowDensity) == isSolid(highDensity)) continue;

    // Point où la densité, supposée linéaire sur l'arête, s'annule. Dénominateur non nul :
    // un seul des deux nœuds est plein.
    float t = lowDensity / (lowDensity - highDensity);
    float3 pos = float3(lowNodeWorld);
    pos[axis] += t * float(chunk.step);

    // Atomique : chaque arête reçoit un indice différent, dans un ordre quelconque.
    uint vertexIndex;
    InterlockedAdd(counters[0].vertexCount, 1u, vertexIndex);
    if (vertexIndex < MAX_VERTICES) {
      vertices[vertexIndex] = provisionalVertex(pos);
    } else {
      // Plus de place : compté pour que le débordement se voie, signalé à qui lira l'arête.
      vertexIndex = NO_VERTEX;
    }
    edgeVertices[edgeIndex(slot, int3(nodeInBlock), axis)] = vertexIndex;
  }
}
