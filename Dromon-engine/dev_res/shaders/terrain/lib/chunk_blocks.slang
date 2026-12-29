// Commun aux passes du mailleur GPU du terrain (blocs actifs, sommets, triangles) :
// densité, découpage en blocs, structs partagées. Chaque passe déclare elle-même ses push
// constants et ses buffers, et les donne en paramètre aux fonctions d'ici.
//
// Deux zones à ne pas confondre, vues de dessus (exemple : L0, 64 cellules, marge de 12) :
//
//   -12      0                64      76
//     ┌──────────────────────────────┐
//     │ marge                        │   **Grille de hauteurs** = chunk + marge :
//     │      ┌────────────────┐      │   tout ce qu'on peut LIRE.
//     │      │     chunk      │      │
//     │      │                │      │   **Chunk** : tout ce qu'on MAILLE. Aucun sommet
//     │      └────────────────┘      │   ni triangle dans la marge, qui ne sert qu'à
//     │                              │   calculer normales et pentes près des bords.
//     └──────────────────────────────┘
//
// Vocabulaire (coordonnées entières, comptées depuis le coin du **chunk**) :
// - **nœud** : point où la densité est évaluée. Voisins espacés de `step` voxels. Nœuds du
//   chunk : 0 à `cellsPerSide` inclus en x et y ; nœuds de la marge : au-delà, donc aussi
//   négatifs. z part du fond du monde ;
// - **cellule** : cube entre 8 nœuds, nommé par son nœud le plus bas ;
// - **arête** : segment entre deux nœuds voisins, possédé par le plus bas des deux ;
// - **bloc** : `BLOCK_SIZE`³ nœuds, avec les cellules et arêtes qu'ils nomment ou possèdent.
//
// ⚠ Constantes et structs synchronisées avec block_compute_pass.rs (`EDGES_PER_BLOCK` :
// vertex_compute_pass.rs).
#pragma once

static const int BLOCK_SIZE = 8;
// Capacité de `activeBlocks`. `blockCount` peut la dépasser : les blocs en trop sont ignorés.
static const uint MAX_BLOCKS = 1024;
// `blockSlots` : la surface ne traverse pas ce bloc.
static const uint NO_BLOCK = 0xFFFFFFFFu;
// `edgeVertices` : arête traversée, mais dont le sommet n'a pas eu de place.
static const uint NO_VERTEX = 0xFFFFFFFFu;
// Arêtes possédées par un bloc : 3 par nœud (axes x, y, z), soit 1 536.
static const uint EDGES_PER_BLOCK = 3 * BLOCK_SIZE * BLOCK_SIZE * BLOCK_SIZE;

// Le chunk à mailler. Scalaires de 4 octets seulement, comme `HeightGridPushConstants`.
struct ChunkPushConstants {
  // ── Chunk, sans marge ──
  // Coin du chunk, coordonnées monde (voxels).
  int originX;
  int originY;
  // Écart entre nœuds (voxels) : `1 << lod`.
  int step;
  // Cellules du chunk par côté (64 en L0, 4 en L4) ; il a donc un nœud de plus.
  int cellsPerSide;
  // Blocs par côté : `cellsPerSide / BLOCK_SIZE + 1` (9 en L0). Le bloc en plus porte les
  // nœuds du bord haut (x ou y = `cellsPerSide`) : ils ne nomment aucune cellule du chunk,
  // mais possèdent des arêtes de ses dernières cellules. Ses autres nœuds sont hors du
  // chunk : à ignorer. En L4, un seul bloc contient tout (4 cellules, 5 nœuds).
  int blocksPerSide;
  // Couches de blocs, du fond du monde à son plafond.
  int blockLayers;

  // ── Grille de hauteurs, marge comprise ──
  // Nœuds de la grille par côté : pas d'une ligne à la suivante dans `heights`.
  int heightsSide;
  // Indice dans `heights` du nœud (0, 0) du **chunk**, et non du coin de la grille : la
  // marge est déjà sautée.
  int firstHeight;
};

struct ChunkMeshCounters {
  // Arguments du dispatch indirect des passes suivantes : un groupe par bloc actif.
  // `blockCount` est aussi le compteur qui numérote les blocs ; les deux autres valent 1.
  uint blockCount;
  uint groupsY;
  uint groupsZ;
  uint vertexCount;
  uint indexCount;
};

// ─── Densité ─────────────────────────────────────────────────────────────────
// Avec `blockMayContainSurface`, seul endroit qui sait que le terrain est une grille de
// hauteurs : grottes et édits se brancheront ici.

// Relief (voxels) à la colonne `node`, comptée depuis le coin du chunk. Valable aussi dans
// la marge : `node` peut être négatif ou dépasser `cellsPerSide`.
float nodeHeight(StructuredBuffer<float> heights, ChunkPushConstants chunk, int2 node) {
  return heights[chunk.firstHeight + node.x + chunk.heightsSide * node.y];
}

// Densité signée au nœud : > 0 dans la matière.
// ⚠ Toutes les passes doivent passer par elle : les triangles relisent les sommets des
// arêtes traversées, qui n'existent que si les deux passes voient les mêmes signes.
float density(StructuredBuffer<float> heights, ChunkPushConstants chunk, int3 node) {
  return nodeHeight(heights, chunk, node.xy) -float(node.z * chunk.step);
}

// Seuil 0 = `ISO_LEVEL` ; un nœud pile sur la surface est plein, comme sur CPU.
bool isSolid(float density) {
  return density >= 0.0;
}

// La surface peut-elle traverser une arête du bloc de couche `blockZ` ? `minHeight` et
// `maxHeight` : relief sur les nœuds **du chunk** que touche le bloc, soit les siens et les
// premiers du bloc suivant, où aboutissent ses dernières arêtes. Jamais ceux de la marge.
//
// Test prudent : `true` à tort coûte un bloc vide, `false` à tort ferait un trou.
bool blockMayContainSurface(ChunkPushConstants chunk, float minHeight, float maxHeight, int blockZ) {
  int bottom = blockZ * BLOCK_SIZE * chunk.step;
  int top = bottom + BLOCK_SIZE * chunk.step;
  bool someSolid = isSolid(maxHeight - float(bottom));
  bool someEmpty = !isSolid(minHeight - float(top));
  return someSolid && someEmpty;
}

// ─── Blocs ───────────────────────────────────────────────────────────────────

// Indice du bloc dans `blockSlots`.
uint blockIndex(ChunkPushConstants chunk, int3 block) {
  return uint(block.x + chunk.blocksPerSide * (block.y + chunk.blocksPerSide * block.z));
}

// Position sur 20 bits : x et y sur 4 (9 blocs par côté au plus), z sur 12, soit 4 096
// couches ou 32 768 voxels au pas 1 (monde actuel : 1 800 voxels, 226 couches). Les 12 bits
// de poids fort sont libres.
uint packBlock(int3 block) {
  return uint(block.x | (block.y << 4) | (block.z << 8));
}

int3 unpackBlock(uint packed) {
  return int3(packed & 0xFu, (packed >> 4) & 0xFu, (packed >> 8) & 0xFFFu);
}

// ─── Arêtes ──────────────────────────────────────────────────────────────────

// Indice d'une arête dans `edgeVertices`. `slot` : numéro du bloc actif qui la possède ;
// `nodeInBlock` : son nœud bas, compté depuis le coin du **bloc** (0 à 7) ; `axis` : 0, 1, 2
// pour x, y, z.
uint edgeIndex(uint slot, int3 nodeInBlock, int axis) {
  int node = nodeInBlock.x + BLOCK_SIZE * (nodeInBlock.y + BLOCK_SIZE * nodeInBlock.z);
  return slot * EDGES_PER_BLOCK + uint(3 * node + axis);
}
