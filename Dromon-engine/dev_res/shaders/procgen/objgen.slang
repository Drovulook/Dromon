// Harnais d'objgen : évalue la densité d'une recette sur une grille 3D. La recette
// (`<app>/dev_res/objgen/<nom>.slang`) inclut ce fichier puis définit density() (contrat :
// lib/objgen.slang). Un thread par nœud ; contrat de grille : assets_gen/common/grid.rs.
#include "lib/objgen.slang"

// ⚠ Disposition synchronisée avec `GridPushConstants` (grid.rs).
struct GridPushConstants {
  float3 origin; // position du nœud (0, 0, 0)
  float step;    // pas entre nœuds
  uint3 dims;    // nœuds par axe
  uint seed;
};
[[vk::push_constant]]
ConstantBuffer<GridPushConstants> grid;

// Nœud (i, j, k) à l'indice i + nx·(j + ny·k).
[[vk::binding(0, 0)]] RWStructuredBuffer<float> densityGrid;

[shader("compute")]
[numthreads(4, 4, 4)]
void densityMain(uint3 id: SV_DispatchThreadID) {
  if (any(id >= grid.dims)) return;
  float3 p = grid.origin + grid.step * float3(id);
  // Vide hors du cube [-1, 1]³ : mesh fermé quelle que soit la recette.
  float d = min(density(p, grid.seed), -sdBox(p, float3(1.0)));
  densityGrid[id.x + grid.dims.x * (id.y + grid.dims.y * id.z)] = d;
}

// Passe des matériaux : défini par le moteur (-D) si la recette définit materials() ;
// sans garde, Slang refuserait les recettes qui ne la définissent pas.
#ifdef OBJGEN_MATERIALS

// ⚠ Disposition synchronisée avec `PointsPushConstants` (points.rs).
struct PointsPushConstants {
  uint count;
  uint seed;
};
[[vk::push_constant]]
ConstantBuffer<PointsPushConstants> points;

// Bindings 1 et 2 : le 0 de `densityGrid` donnerait l'avertissement E39001 (overlap).
// Positions en float4 (w ignoré) : un float3 occuperait de toute façon 16 octets.
[[vk::binding(1, 0)]] StructuredBuffer<float4> pointPositions;

struct MaterialSample {
  uint4 ids;
  float4 weights;
};
[[vk::binding(2, 0)]] RWStructuredBuffer<MaterialSample> materialSamples;

[shader("compute")]
[numthreads(64, 1, 1)]
void materialsMain(uint3 id: SV_DispatchThreadID) {
  if (id.x >= points.count) return;
  MaterialMix m = materials(pointPositions[id.x].xyz, points.seed);
  materialSamples[id.x] = { m.ids, m.weights };
}

#endif
