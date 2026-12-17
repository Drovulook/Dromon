#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.12"
# dependencies = ["mcp>=2.3,<3"]
# ///
"""Pont MCP : présente le moteur Dromon à Claude comme une liste d'outils.

Lancé par Claude Code (cf. `.mcp.json` de l'app), il dialogue en JSON-RPC sur
stdin/stdout et relaie chaque outil en commande sur le socket du moteur.
⚠ Ne jamais écrire sur stdout (`print`) : c'est le canal du protocole. Diagnostics →
stderr.

Usage : uv run --script claude_mcp/dromon_mcp.py --app <binaire>
"""

import argparse
import time
from pathlib import Path
from typing import Any, Literal

from mcp.server.mcpserver import Image, MCPServer
from mcp.server.mcpserver.exceptions import ToolError

from dromon_client import TIMEOUT_SECS, request
from log_listener import LogListener

INSTRUCTIONS = """\
Pilote le moteur de jeu Dromon en cours d'exécution (lancé par l'utilisateur, pas par
ces outils). Conventions : monde Z-up (+Z = haut), positions en voxels ; yaw 0° = +X,
90° = +Y ; pitch > 0 = regard vers le haut. La caméra est bornée au disque du monde.
Si un outil répond « moteur injoignable », demander à l'utilisateur de (re)lancer l'app.
"""

mcp = MCPServer("dromon", instructions=INSTRUCTIONS)

REPO_ROOT = Path(__file__).resolve().parent.parent

# Binaire ciblé (`--app`) et écoute de ses logs, fixés dans `main` avant de servir.
APP = ""
LOGS: LogListener | None = None


def call(cmd: str, timeout: float = TIMEOUT_SECS, **args: Any) -> Any:
    """Envoie `cmd` (les args à `None` sont omis : valeur actuelle conservée) et rend le
    résultat. Échec → `ToolError`, que l'agent reçoit comme message d'erreur."""
    args = {key: value for key, value in args.items() if value is not None}
    try:
        reply = request(APP, cmd, args, timeout)
    except OSError as e:  # socket absent, connexion refusée, pas de réponse
        raise ToolError(f"moteur « {APP} » injoignable ou figé : {e}") from e
    if not reply["ok"]:
        raise ToolError(reply["error"])
    return reply["result"]


# ─── Outils ──────────────────────────────────────────────────────────────────────
# La docstring est la description lue par l'agent ; les annotations de type donnent
# le schéma des paramètres.


@mcp.tool()
def ping() -> str:
    """Vérifie que le moteur répond ("pong")."""
    return call("ping")


@mcp.tool()
def camera_get() -> dict[str, Any]:
    """Pose de la caméra : pos [x, y, z], yaw_deg dans [0, 360[, pitch_deg, fov_deg."""
    return call("camera.get")


@mcp.tool()
def camera_teleport(
    pos: tuple[float, float, float],
    yaw_deg: float | None = None,
    pitch_deg: float | None = None,
) -> dict[str, Any]:
    """Déplace la caméra en `pos` [x, y, z] et l'oriente (angles omis : inchangés).
    Refusé hors du disque du monde. Rend la nouvelle pose."""
    return call("camera.teleport", pos=pos, yaw_deg=yaw_deg, pitch_deg=pitch_deg)


@mcp.tool()
def time_get() -> dict[str, Any]:
    """Horloge du jeu : day, hour dans [0, 24), paused, time_scale (0 = figée)."""
    return call("time.get")


@mcp.tool()
def time_pause() -> dict[str, Any]:
    """Fige le temps : soleil, vagues et étoiles (la caméra reste mobile)."""
    return call("time.pause")


@mcp.tool()
def time_resume() -> dict[str, Any]:
    """Relance le temps à sa vitesse d'avant la pause."""
    return call("time.resume")


@mcp.tool()
def time_set(hour: float) -> dict[str, Any]:
    """Règle l'heure dans [0, 24) (même jour). Rend l'état de l'horloge."""
    return call("time.set", hour=hour)


@mcp.tool()
def screenshot(wait_s: float = 0.0) -> list:
    """Capture la fenêtre du jeu : l'image, et le chemin du PNG (temporaire, supprimé à
    l'arrêt du moteur). `wait_s` (0–30) : attente avant la capture, le temps que le
    terrain se charge après un déplacement ou une régénération (quelques secondes).
    Coûte ~1 500–2 000 tokens : n'en prendre que pour juger un changement visible."""
    time.sleep(min(max(wait_s, 0.0), 30.0))
    path = call("screenshot")["path"]
    return [f"capture : {path}", Image(path=path)]


@mcp.tool()
def texgen(recipe: str, size: int = 2048, seed: int = 0) -> dict[str, Any]:
    """Génère les textures (couleur, hauteur, normale, AO) de la recette
    `dev_res/texgen/<recipe>.slang` et les écrit dans `work/texgen/materials/<recipe>/`
    (PNG lisibles). Les matériaux en `texture: Generated("<recipe>")` de
    `config/materials.ron` (terrain et objets) les rechargent aussitôt. `size` : puissance
    de 2 de 64 à 4096 (2048 = taille des autres textures, sinon le matériau repasse en
    couleur unie) ; `seed` : graine passée à la recette. Rend le dossier, la plage de hauteur
    brute (unités de tuile) et les durées. Erreur de compilation → message de slangc
    (fichier, ligne). Gèle le jeu le temps de la génération (~1 s)."""
    return call("texgen", timeout=60.0, recipe=recipe, size=size, seed=seed)


@mcp.tool()
def texgen_delete(path: str) -> str:
    """Supprime définitivement un fichier de `dev_res/texgen/`. `path` : relatif à ce
    dossier, ex. "seamtest.slang" ou "lib/old.slang". Ne supprime ni dossier, ni fichier
    hors de `dev_res/texgen/`. Sans effet sur les PNG déjà générés dans `work/`."""
    root = (REPO_ROOT / "apps" / APP / "dev_res" / "texgen").resolve()
    # Résolu avant le contrôle : `..` et liens symboliques ne peuvent pas en sortir.
    target = (root / path).resolve()
    if not target.is_relative_to(root):
        raise ToolError(f"hors de dev_res/texgen/ : {path}")
    if not target.is_file():
        raise ToolError(f"fichier introuvable : {path}")
    target.unlink()
    return f"supprimé : {target.relative_to(root)}"


@mcp.tool()
def objgen(recipe: str, seed: int = 0, res: int = 128) -> dict[str, Any]:
    """Génère le modèle 3D de la recette `dev_res/objgen/<recipe>.slang` et l'écrit, avec
    sa fiche, dans `work/objgen/models/<recipe>-<seed>-r<res>/`. `seed` : graine passée à
    la recette (une graine = une variante) ; `res` : cellules par côté de la grille, de 8
    à 320 (les triangles croissent comme res² : ne monter que si la silhouette l'exige). Rend `model` et `generated`, à passer tels
    quels à `object_spawn`, la fiche (`info`), sommets, triangles et durées. Erreur de
    compilation → message de slangc (fichier, ligne). Régénérer un modèle déjà posé :
    `object_clear` avant `object_spawn`. Gèle le jeu le temps de la génération."""
    return call("objgen", timeout=60.0, recipe=recipe, seed=seed, res=res)


@mcp.tool()
def object_models() -> list[dict[str, Any]]:
    """Modèles 3D disponibles : `[{"model": nom, "generated": bool, "info": chemin|null}]`.
    `model` et `generated` se passent tels quels à `object_spawn`. `info` : chemin absolu
    de la fiche `model.ron` (description, min/max/size, sommets, triangles) ; la lire avant
    de choisir `scale` et `pos`. Seule source fiable : ne pas chercher les modèles dans les
    dossiers."""
    return call("object.models")


@mcp.tool()
def object_spawn(
    model: str,
    pos: list[float],
    rotation_deg: list[float] | None = None,
    scale: float | list[float] | None = None,
    generated: bool = True,
) -> dict[str, Any]:
    """Pose un modèle 3D dans la scène (mode lookdev seulement, cf. `config/debug.ron` →
    `lookdev`). `model` : nom du dossier ; `generated=True` → `work/objgen/models/
    <model>/scene.gltf`, à défaut `res/models/<model>/` ; `False` → `res/models/<model>/`
    seulement. `pos` [x, y, z] (sol en z = 0) ; `rotation_deg` [x, y, z] en degrés,
    appliqués autour de X, puis Y, puis Z ; `scale` : nombre ou [x, y, z]. Unités et
    origine du fichier conservées. Rend l'`id` de l'objet. Un modèle déjà chargé n'est
    pas relu : après l'avoir régénéré, `object_clear` puis `object_spawn`."""
    source = {"Generated" if generated else "Files": model}
    return call(
        "object.spawn", model=source, pos=pos, rotation_deg=rotation_deg, scale=scale
    )


@mcp.tool()
def object_remove(id: int) -> dict[str, Any]:
    """Retire l'objet `id` rendu par `object_spawn` (le sol ne se retire pas)."""
    return call("object.remove", id=id)


@mcp.tool()
def object_clear() -> dict[str, Any]:
    """Retire tous les objets posés (pas le sol) et oublie les modèles chargés : le
    prochain `object_spawn` relit leurs fichiers. Rend le nombre d'objets retirés."""
    return call("object.clear")


@mcp.tool()
def logs_tail(n: int = 50, level: Literal["INFO", "WARN", "ERROR"] = "INFO") -> str:
    """Derniers logs du moteur (les plus récents en dernier), horodatés à la réception.
    level : INFO = tout ; WARN = avertissements, erreurs et validation Vulkan ;
    ERROR = erreurs seules. Les lignes [BRIDGE] signalent connexion et perte du moteur.
    Après une modification d'un fichier de config, vérifier ici que le rechargement a
    réussi. Ne contient que les logs reçus depuis le démarrage de ce pont."""
    lines = LOGS.tail(max(n, 1), level)
    return "\n".join(lines) or "(aucun log reçu à ce niveau)"


def main():
    global APP, LOGS
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--app", required=True, help="binaire ciblé (ex. ai_sandbox)")
    APP = parser.parse_args().app
    LOGS = LogListener(APP)
    LOGS.start()
    mcp.run("stdio")


if __name__ == "__main__":
    main()
