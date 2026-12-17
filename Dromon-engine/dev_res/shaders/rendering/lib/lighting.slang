// Éclairage : ambiant du ciel et soleil. Partagé par le terrain et les objets.
#pragma once
#include "bindings.slang"
#include "materials.slang"

// Ambiant hémisphérique pour la normale unitaire `N` : une face voit d'autant plus de
// ciel qu'elle est tournée vers le haut ; le reste de son hémisphère voit le sol, qui
// n'en renvoie que `ground_bounce` (ubo.ambient.w). N.z * 0.5 + 0.5 : face verticale =
// moitié ciel, moitié sol (saturate(N.z) la mettait entièrement côté sol : troncs et
// falaises trop sombres à l'ombre).
float3 hemisphereAmbient(float3 N) {
  float3 sky = ubo.ambient.rgb; // varie avec l'heure (day_night.rs)
  float skyFactor = N.z * 0.5 + 0.5; // 0 = face au sol, 1 = face au ciel
  return lerp(sky * ubo.ambient.w, sky, skyFactor);
}

// Couleur éclairée de `surface` : ambiant du ciel + soleil atténué par `shadow`.
// `lightCol` = couleur × intensité du soleil.
float3 shadeSurface(Surface surface, float3 L, float3 lightCol, float shadow) {
  float3 Nd = surface.normal;
  // Ambiant MULTIPLIÉ par la couleur du matériau (et non ajouté) : les zones à l'ombre
  // gardent leur teinte au lieu d'être délavées vers un gris blanchâtre.
  float3 ambient = hemisphereAmbient(Nd);
  // AO des textures : sur l'ambiant seul (ciel caché au fond des creux) ; le direct
  // est déjà modulé par la normale de détail et l'ombre.
  ambient *= lerp(1.0, surface.ao, textureAoStrength());
  return surface.albedo * (ambient + lightCol * max(dot(Nd, L), 0.0) * shadow);
}
