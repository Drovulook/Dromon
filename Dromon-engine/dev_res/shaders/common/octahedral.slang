// Directions unitaires compactées en 2 × 16 bits (octaèdre déplié en carré).
// ⚠ Inverse de `encode_octahedral` (render_resources/terrain_vertex.rs), qui décrit la
// méthode.
#pragma once

// `packed` : x dans les 16 bits de poids faible, y au-dessus, entiers signés (±32767 = ±1).
// ⚠ Ne jamais interpoler `packed` ni ses coordonnées : deux directions proches peuvent être
// à des bords opposés du carré. Décoder d'abord, mélanger ensuite.
float3 decodeOctahedral(uint packed) {
  // Aller-retour de décalages sur un `int` : propage le bit de signe des 16 bits.
  int2 quantized = int2(int(packed << 16) >> 16, int(packed) >> 16);
  float2 square = float2(quantized) / 32767.0;

  float3 direction = float3(square, 1.0 - abs(square.x) - abs(square.y));
  // z < 0 : point rabattu dans un coin du carré. Le rabat est sa propre inverse :
  // `(1 − |y|)·signe(x)` = `x − signe(x)·fold`, avec `fold = |x| + |y| − 1 = −z`.
  float fold = max(-direction.z, 0.0);
  direction.x += direction.x >= 0.0 ? -fold : fold;
  direction.y += direction.y >= 0.0 ? -fold : fold;
  return normalize(direction);
}
