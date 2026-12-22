// Grille de hauteurs du terrain : `worldHeight` en chaque nœud d'une grille carrée du
// monde. Un thread par nœud. Première passe du maillage sur GPU.
//
// Ne connaît ni chunk ni marge : l'appelant donne le premier nœud (marge déduite) et le pas.
#include "terrain/lib/world_height.slang"

// ⚠ = taille de groupe côté Rust.
static const uint WORKGROUP_SIZE = 8;

// ⚠ Disposition à synchroniser avec le miroir Rust. Scalaires de 4 octets seulement, comme
// `WorldHeightParams`.
struct HeightGridPushConstants {
  // Coordonnées monde (voxels) du nœud (0, 0). Entières : tous les nœuds le sont, et un
  // `float` les représente exactement jusqu'à 2^24.
  int originX;
  int originY;
  // Écart entre nœuds (voxels) : `1 << lod`.
  int step;
  // Nœuds par côté.
  uint side;
  // Indice du nœud (0, 0) dans `heights` : plusieurs grilles partagent le buffer.
  uint firstHeight;
};
[[vk::push_constant]]
ConstantBuffer<HeightGridPushConstants> grid;

// Un seul élément. Storage buffer : trop gros pour les push constants (340 octets, 128
// garantis par Vulkan).
[[vk::binding(0, 0)]] StructuredBuffer<WorldHeightParams> heightParams;
// Tables des bruits, bout à bout (`permutation_tables`, gpu_params.rs).
[[vk::binding(1, 0)]] StructuredBuffer<uint> permutations;
// Nœud (x, y) à l'indice `firstHeight + x + side · y`.
[[vk::binding(2, 0)]] RWStructuredBuffer<float> heights;

// Cartes du monde : le set 3 du rendu, branché ici en set 1. ⚠ Bindings synchronisés avec
// `WorldMaps` ; seuls les deux utiles sont déclarés.
[[vk::binding(0, 1)]] Sampler2D coastDistanceMap;
[[vk::binding(3, 1)]] Sampler2D mountainMaskMap;

// Grille macro stockée en texture. `Load` et non `Sample` : la valeur exacte d'une cellule,
// l'interpolation bicubique étant faite par `macroBicubic`.
struct TextureMacroGrid : IMacroGrid {
  Sampler2D map;
  float cellValue(int2 cell) { return map.Load(int3(cell, 0)).r; }
};

[shader("compute")]
[numthreads(WORKGROUP_SIZE, WORKGROUP_SIZE, 1)]
void heightGridMain(uint3 id: SV_DispatchThreadID) {
  // Le dernier groupe déborde quand `side` n'est pas un multiple de la taille de groupe.
  if (any(id.xy >= grid.side)) return;

  int2 node = int2(grid.originX, grid.originY) + grid.step * int2(id.xy);
  TextureMacroGrid coastDistanceGrid = { coastDistanceMap };
  TextureMacroGrid mountainMaskGrid = { mountainMaskMap };
  heights[grid.firstHeight + id.x + grid.side * id.y] =
      worldHeight(heightParams[0], permutations, coastDistanceGrid, mountainMaskGrid, float2(node));
}
