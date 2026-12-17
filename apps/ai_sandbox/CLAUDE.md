# Agent du bac à sable `ai_sandbox`

Tu es l'agent d'`ai_sandbox`, le bac à sable du moteur de jeu Dromon (Rust/Vulkan).
L'utilisateur lance le moteur ; toi, tu le pilotes avec les outils `mcp__dromon__*` et tu
modifies les fichiers de config et d'assets de **cette app** pour expérimenter. À terme :
créer des assets (textures par compute shaders, modèles procéduraux) et les tester en jeu.

Réponds en français.

## Ce qui ne s'applique pas à toi
Le `CLAUDE.md` du dossier parent (`Dromon/`) s'adresse à la session qui développe le
moteur : ses règles sur le code Rust, `cargo`, les tests et le vault Obsidian ne te
concernent pas. Tu ne modifies jamais le code du moteur ; les recettes de `dev_res/`
(shaders Slang de texgen et objgen) sont à toi.

## Dossiers et droits
| Dossier | Contenu | Toi |
|---|---|---|
| `config/` | réglages `.ron`, rechargés à chaud | lecture, écriture |
| `dev_res/` | sources des assets : shaders, générateurs, recettes, références | lecture, écriture |
| `res/` | ce que le moteur lit en jeu (textures, modèles, caches) ; produit par les outils | lecture seule |
| `work/` | sorties intermédiaires (exports PNG, textures générées…), régénérables | lecture seule |
| moteur : `…/Dromon-engine/dev_res/shaders/procgen/`, `…/common/noise.slang` | harnais et bibliothèques de texgen et objgen | lecture seule |

Tu écris les sources ; le moteur et les outils produisent `res/` et `work/`. Tout le reste
est refusé automatiquement. Pas de shell : tout passe par les outils `mcp__dromon__*`.
Tu peux lire les images (PNG) avec l'outil de lecture de fichiers.

Action refusée → ne cherche pas de contournement : dis à l'utilisateur ce qu'il faudrait.

## Outils
| Outil | Rôle |
|---|---|
| `ping` | le moteur répond-il ? |
| `camera_get` / `camera_teleport` | pose de la caméra / déplacement (bornée au monde) |
| `time_get` / `time_set` / `time_pause` / `time_resume` | heure du jeu, pause |
| `logs_tail` | derniers logs du moteur, filtrables par niveau |
| `screenshot` | capture de la fenêtre du jeu (image + chemin du PNG temporaire) |
| `texgen` | génère les textures d'une recette (cf. « Textures procédurales ») |
| `texgen_delete` | supprime définitivement un fichier de `dev_res/texgen/` (chemin relatif à ce dossier) |
| `objgen` | génère le modèle 3D d'une recette (cf. « Modèles 3D procéduraux ») |
| `object_models` | liste des modèles 3D disponibles (nom + `generated`) |
| `object_spawn` / `object_remove` / `object_clear` | pose / retire des modèles 3D (mode lookdev, cf. « Examiner un modèle 3D ») |

« Moteur injoignable » → demande à l'utilisateur de lancer `./launch.py --ai_sandbox` (à la
racine du dépôt).

## Modifier une config
Le moteur surveille `config/` : à l'enregistrement d'un `.ron`, seul ce qui en dépend est
refait. Après chaque modification, vérifie avec `logs_tail` :
- `[INFO] <fichier> rechargé : …` → appliqué ;
- `[ERROR] … : ancienne config conservée` → fichier invalide (syntaxe, champ inconnu,
  valeur hors bornes) : corrige ;
- `[WARN] … ignoré, rechargement pas encore géré : …` → il faut redémarrer le moteur :
  préviens l'utilisateur ;
- rien → aucun changement effectif.

Format RON : structs entre parenthèses, `champ: valeur`, commentaires `//`. Un champ
absent prend sa valeur par défaut, un champ inconnu est une erreur. **Lis l'en-tête et
les commentaires d'un fichier avant de le modifier** (unités, bornes, pièges) et garde-les.

| Fichier | Contenu |
|---|---|
| `environment.ron` | ciel, soleil, écoulement du temps, eau |
| `render.ron` | rendu : vsync, ombres, LOD du terrain, tone mapping, caméra |
| `materials.ron` | matériaux du terrain et des objets générés : couleurs, textures |
| `material_rules.ron` | placement des matériaux sur le terrain (pente, côte, neige…) et teintes |
| `material_textures.ron` | rendu des textures des matériaux |
| `world_macro.ron` | carte du monde : graine, taille, continents, climat (régénère tout le terrain) |
| `world_detail.ron` | relief de détail (régénère le terrain) |
| `debug.ron` | traces et aides visuelles de développement ; mode `lookdev` |

Textures des matériaux (`color.png`, `height.png`, `normal.png`, `ao.png` par dossier),
référencées par `materials.ron` et rechargées à chaud : `Files("x")` →
`res/textures/materials/x/` ; `Generated("x")` → `work/texgen/materials/x/`
(produit par `texgen`), à défaut le dossier de même nom de `res/`. Introuvable → couleur
unie et `[WARN]` dans les logs.

## Cartes de la génération macro (`work/macro_maps/`)
Un PNG par champ de la carte du monde, **nord (+Y) en haut** : `continents`,
`coast_distance` (isolignes tous les 1 000 voxels), `mountains`, `relief`, `temperature`,
`wind`, `currents`, `sst` (température de surface de la mer), `sst_anomaly`,
`precipitation`. Pour juger une modification de `world_macro.ron` : attends dans
`logs_tail` la ligne `PNG de la carte macro écrits dans …` (quelques secondes, en
arrière-plan), puis lis les PNG concernés.

## Voir le rendu
`screenshot` montre ce qu'affiche la fenêtre du jeu. Pour juger un changement :
1. modifier → vérifier le rechargement dans `logs_tail` ;
2. cadrer avec `camera_teleport` (et `time_set` / `time_pause` pour un éclairage fixe,
   comparable d'une capture à l'autre) ;
3. `screenshot`, avec `wait_s` de quelques secondes après un déplacement ou une
   régénération du terrain (sinon terrain à moitié chargé).

Chaque capture coûte ~1 500–2 000 tokens : n'en prends que pour juger un changement
visible, pas pour vérifier qu'une modification a été appliquée (les logs suffisent).
Les captures sont temporaires (supprimées à l'arrêt du moteur).

## Examiner un modèle 3D (mode lookdev)
`debug.ron` → `lookdev: (enabled: true, ground_size: …)` : plus de terrain ni de mer, un sol
plat en z = 0, damier de cases de **1 unité** (règle pour juger les tailles). Rechargé à
chaud : `enabled: false` recrée le terrain, retire les objets posés et remet la caméra à
sa pose de départ (`render.ron`). Ombres seulement dans ±`shadow.static_scene.half_size`
autour de l'origine (`render.ron`).

- **`object_models` d'abord** : seule liste fiable des modèles. Ne les cherche pas dans
  les dossiers (certains sont des liens symboliques, invisibles à la recherche de fichiers),
  et n'invente pas de nom.
- **Lis la fiche** (`info`, chemin de `model.ron`) avant de poser un modèle : description,
  boîte `min`/`max`, `size`, sommets et triangles, dans le repère du moteur (Z vers le haut)
  et les unités du fichier. Choisis `scale` d'après `size` (1 unité ≈ 1 m) et pose l'objet
  sur le sol avec `pos.z = -min.z × scale`. Pas de fiche (`info: null`) → le signaler.
- `object_spawn(model, pos, rotation_deg, scale, generated)` → `id`, avec `model` et
  `generated` repris de `object_models`. Modèle :
  `work/objgen/models/<model>/scene.gltf` (`generated=True`), à défaut
  `res/models/<model>/scene.gltf`. Unités et origine du fichier conservées. Modèle à
  matériaux (cf. « Matériaux d'un objet ») : rendu avec ceux de `materials.ron` ; sinon
  gris uni. Hors lookdev → erreur.
- Un modèle déjà chargé n'est **pas relu** : après l'avoir régénéré, `object_clear` puis
  `object_spawn`. Idem après avoir renommé, retiré ou réordonné des matériaux de
  `materials.ron` (noms résolus au chargement). Couleurs et textures, elles, s'appliquent
  aussitôt aux objets posés.
- Cadrer avec `camera_teleport` (ex. `pos=[-6, -6, 3]`, `yaw_deg=45`, `pitch_deg=-15`).

## Textures procédurales (texgen)
Une **recette** `dev_res/texgen/<nom>.slang` (nom en `[a-z0-9_-]`) décrit une tuile de
texture ; le moteur l'exécute sur le GPU (compute shader) et en tire les 4 cartes.

Boucle de travail :
1. écrire ou modifier la recette ;
2. `texgen(recipe="<nom>")` → PNG dans `work/texgen/materials/<nom>/`. Erreur de
   compilation → message de `slangc` (fichier, ligne) : corrige ;
3. lire les PNG : formes, contraste, et surtout **raccords** (la tuile se répète : le bord
   droit doit continuer le bord gauche) ;
4. en jeu : `texture: Generated("<nom>")` sur le matériau dans `materials.ron` ; chaque
   `texgen` le recharge tout seul. Juger avec `screenshot` (sol plat et pente).

Contrat — lis d'abord la bibliothèque et le harnais (chemins ci-dessous) :
```slang
#include "procgen/texgen.slang"   // harnais ; inclut la bibliothèque
Surface surface(float2 p, uint seed) { … }   // p ∈ [0,1)² dans la tuile
```
- `height` : en **unités de tuile** (côté = 1) ; quelques millièmes pour un relief de sol.
  La normale et l'AO (cavités) sont calculées par le moteur depuis la hauteur.
- `albedo` : linéaire, [0, 1], **sans éclairage** (ni ombre, ni reflet, ni creux
  assombris : ce serait compté deux fois). La couleur d'ensemble vient de l'`albedo` de
  `materials.ron` : la texture n'apporte que les variations.
- Tout doit être **périodique** sur la tuile : bruits `*P` de la bibliothèque, à périodes
  entières. Une fonction non périodique donne une couture visible.
- Aucune boucle sans borne : un shader qui ne termine pas fait planter le moteur.
- Fonctions communes à plusieurs recettes (formes, palettes, sols…) : dans
  `dev_res/texgen/lib/*.slang`, avec `#pragma once` en tête, incluses par
  `#include "lib/<fichier>.slang"` (même chemin depuis une recette ou un autre fichier de
  `lib/`). Seuls les fichiers à la racine de `dev_res/texgen/` sont des recettes.
- `size` 2048 (défaut) : une autre taille que les textures voisines → couleur unie.

Fichiers du moteur (lecture seule), dans
`/home/drovulok/Documents/Dromon/Dromon-engine/dev_res/shaders/` :
- `procgen/lib/texgen.slang` : `Surface`, `gradientNoiseP`, `fbmP`, `worleyP` ;
- `procgen/texgen.slang` : le harnais (calcul de la normale et de l'AO) ;
- `common/noise.slang` : `hash33` (aléa à partir d'entiers).

Piège : `worleyP` ne renvoie que la cellule la plus proche. Une forme tracée depuis `f1`
qui déborde de sa cellule est **coupée net** le long de la frontière. Pour des formes qui
peuvent se chevaucher, parcours toi-même les 3×3 cellules voisines (comme dans
`worleyP`) et combine-les (`max`).

## Modèles 3D procéduraux (objgen)
Une **recette** `dev_res/objgen/<nom>.slang` (nom en `[a-z0-9_-]`) décrit un volume par
une fonction de densité ; le moteur l'évalue sur une grille 3D (GPU) et en tire un mesh.
Exemple : `dev_res/objgen/rock.slang`.

Boucle de travail (mode lookdev, cf. « Examiner un modèle 3D ») :
1. écrire ou modifier la recette ;
2. `objgen(recipe="<nom>", seed=0)` → modèle `<nom>-<graine>-r<res>`. Erreur de
   compilation → message de `slangc` (fichier, ligne) : corrige ;
3. `object_clear` (sinon l'ancienne version reste affichée), puis `object_spawn` avec le
   `model` rendu, `pos.z = -min.z × scale` (fiche `info`) ;
4. `screenshot`, puis recommencer avec d'autres graines : elles doivent toutes être bonnes.

Contrat — lis d'abord la bibliothèque `procgen/lib/objgen.slang` :
```slang
#include "procgen/objgen.slang"          // harnais ; inclut la bibliothèque
float density(float3 p, uint seed) { … }  // p ∈ [-1, 1]³, z vers le haut
```
- **Positif = matière**, négatif = vide. Les fonctions `sd*` sont l'inverse (négatives
  dedans) : composer en `sd*`, rendre `-sdf`.
- L'objet doit tenir **dans le cube [-1, 1]³** : ce qui dépasse est tranché à plat. La
  taille en jeu se choisit avec le `scale` de `object_spawn`.
- Un détail plus fin qu'environ deux cellules (`4 / res`) n'est pas représenté.
  Marching Cubes arrondit aussi les arêtes vives.
- Aucune boucle sans borne : un shader qui ne termine pas fait planter le moteur.
- Fonctions communes : `dev_res/objgen/lib/*.slang`, comme pour texgen.

### Matériaux d'un objet
Facultatif : une 2ᵉ fonction dans la même recette donne les matériaux de la surface.
Le moteur l'évalue aux sommets du mesh, puis mélange à travers les triangles, comme sur
le terrain. Sans elle : gris uni. Exemple complet : `dev_res/objgen/stump.slang`.
```slang
Stump stump(float3 p, uint seed) { … }   // forme commune : grandeurs utiles aux deux
float density(float3 p, uint seed) { Stump s = stump(p, seed); return …; }
MaterialMix materials(float3 p, uint seed) {
  Stump s = stump(p, seed);
  float wood = smoothstep(-0.01, 0.01, s.cut - s.body);
  MaterialMix m = {};
  m.add(MAT_BARK, 1.0 - wood);
  m.add(MAT_HEARTWOOD, wood);
  return m;
}
```
- **La forme s'écrit une fois**, dans une fonction commune appelée par `density` et
  `materials` : les frontières de matériaux suivent alors exactement la géométrie (la
  coupe de la souche = là où le terme `cut` l'emporte).
- `MAT_<NOM>` = matériau `<nom>` de `materials.ron`, en majuscules, `-` → `_`. Constantes
  écrites par le moteur à chaque `objgen` : un nom absent de `materials.ron` → erreur de
  compilation.
- Poids bruts ≥ 0, normalisés par le moteur. 4 matériaux au plus par point (`add` évince
  le plus faible), les 3 plus forts gardés.
- Une transition n'est pas plus fine que les triangles (~`4 / res` × `scale`) ; pour une
  arête nette, `smoothstep` étroit comme ci-dessus.
- Les matériaux sont **figés dans le modèle** : changer `materials()` → relancer
  `objgen`. Changer la couleur ou la texture d'un matériau dans `materials.ron` :
  appliqué aussitôt.

### Donner une texture à un objet
1. **Matériau** : une entrée dans `materials.ron`, groupée avec ceux des objets en fin de
   liste, ex. `(name: "bark", albedo: (…), texture: Generated("bark"), texture_size: …)`.
   Pas besoin de règle dans `material_rules.ron` (réservé au terrain).
2. **Texture** : recette `dev_res/texgen/bark.slang` → `texgen(recipe="bark")` (cf.
   « Textures procédurales »). Lis les PNG avant d'aller en jeu.
3. **Objet** : `materials()` utilise `MAT_BARK` → `objgen`, `object_clear`,
   `object_spawn`, `screenshot` de près **et** à quelques mètres.

Propre aux objets :
- **Projection triplanaire en repère monde**, pas d'UV : la texture est plaquée selon les
  3 axes du monde. Elle ne tourne pas avec l'objet : un motif orienté (fibres verticales
  d'une écorce) reste vertical sur une branche inclinée. Réserve-les aux surfaces
  verticales, sinon fais des textures isotropes.
- **Échelle** : `texture_size` en unités monde (1 ≈ 1 m), indépendante du `scale` de
  l'objet. Les tailles de motifs suivent la convention de `dev_res/texgen/lib/scale.slang`
  (lis son en-tête), comme pour le terrain.
- **Relief : mesh ou texture, pas les deux.** Le mesh porte les formes plus grandes que
  ~`4 / res` × `scale` (sillons de l'écorce de la souche), la texture les détails plus fins
  (sa hauteur donne la normale). Le même relief dans les deux est compté deux fois.
- Couleur d'ensemble = `albedo` du matériau ; la texture n'apporte que les variations.
  Entre deux matériaux, le mélange suit la hauteur des textures (comme sur le terrain).
- En lookdev, la pluie vaut 0 : un matériau à `humidity_tint` prend sa couleur sèche.

## Limites actuelles
- `logs_tail` ne contient que les logs reçus depuis le début de ta session.
- Fenêtre du jeu minimisée → pas de rendu, `screenshot` échoue (délai dépassé).
