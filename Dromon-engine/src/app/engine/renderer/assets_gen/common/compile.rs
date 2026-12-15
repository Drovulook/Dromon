//! Recette → SPIR-V de ses passes, par `slangc` : un processus par point d'entrée,
//! lancés en parallèle. Le SPIR-V est lu sur la sortie standard, sans fichier (pour
//! l'inspecter : relancer la même commande avec `-o x.spv`).

use crate::AppDirs;
use crate::app::logger::Logger;
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Racine des includes des recettes (`procgen/…`). `env!` est développé à la
/// compilation du moteur : c'est bien `Dromon-engine/`, quelle que soit l'app.
const ENGINE_SHADERS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/dev_res/shaders");

/// Options propres à un générateur, communes à tous les points d'entrée.
#[derive(Default)]
pub(crate) struct CompileOptions {
    /// Cherchés après le dossier des recettes, avant les shaders du moteur.
    pub include_dirs: Vec<PathBuf>,
    /// Macros définies (`-D NOM`).
    pub defines: Vec<String>,
}

/// Source d'une recette : `<app>/dev_res/<generator>/<recipe>.slang`.
pub(crate) fn recipe_path(generator: &str, recipe: &str) -> PathBuf {
    recipes_dir(generator).join(format!("{recipe}.slang"))
}

fn recipes_dir(generator: &str) -> PathBuf {
    AppDirs::get().dev_res().join(generator)
}

/// Compile la recette ([`recipe_path`]) : un SPIR-V (mots de 32 bits) par point d'entrée
/// de `entries`, dans le même ordre. En cas d'échec, l'erreur contient la sortie de
/// `slangc` (fichier, ligne, message) : c'est ce que lira l'agent.
pub(crate) fn compile<const N: usize>(
    generator: &str,
    recipe: &str,
    entries: [&str; N],
    options: &CompileOptions,
    logger: &Logger,
) -> Result<[Vec<u32>; N]> {
    let recipes_dir = recipes_dir(generator);
    let source = recipe_path(generator, recipe);
    ensure!(
        source.is_file(),
        "recette `{recipe}` introuvable : {}",
        source.display()
    );

    // Tous lancés avant d'en attendre un. `spawn` peut échouer en route : les processus
    // déjà lancés sont alors attendus avant de rendre l'erreur.
    let mut children = Vec::with_capacity(N);
    for entry in entries {
        match spawn_slangc(&source, &recipes_dir, options, entry) {
            Ok(child) => children.push(child),
            Err(e) => {
                for child in children {
                    let _ = child.wait_with_output();
                }
                return Err(e);
            }
        }
    }
    // Attendre tout le monde avant le premier `?` : il laisserait sinon les suivants
    // tourner sans personne pour les récolter. On garde la première erreur.
    let outputs: Vec<_> = children
        .into_iter()
        .map(|child| finish(child, recipe))
        .collect();
    let mut spirv = Vec::with_capacity(N);
    let mut warnings: Vec<String> = Vec::new();
    for (output, entry) in outputs.into_iter().zip(entries) {
        let (bytes, messages) = output?;
        // Même fichier compilé par chaque passe : sorties souvent identiques, loggées
        // une fois. Comparées en entier : une ligne seule (extrait `^~~`) se répète
        // d'un diagnostic à l'autre.
        if !messages.is_empty() && !warnings.contains(&messages) {
            warnings.push(messages);
        }
        spirv.push(read_spv(bytes, entry)?);
    }
    for messages in &warnings {
        logger.warn(&format!("recette `{recipe}` :\n{messages}"));
    }
    Ok(spirv
        .try_into()
        .unwrap_or_else(|_| unreachable!("un SPIR-V par point d'entrée")))
}

/// Lance `slangc` sur le point d'entrée `entry` de `source`, sans attendre. Sans `-o`,
/// le SPIR-V part sur stdout ; les diagnostics, sur stderr.
/// Includes cherchés depuis `recipes_dir` (fichiers partagés de l'app, `lib/…`), puis
/// ceux de `options`, puis les shaders du moteur (`procgen/…`) : même chemin quel que
/// soit le fichier qui inclut (un include relatif seul partirait du dossier de ce fichier).
fn spawn_slangc(
    source: &Path,
    recipes_dir: &Path,
    options: &CompileOptions,
    entry: &str,
) -> Result<Child> {
    let mut command = Command::new("slangc");
    command.arg(source).arg("-I").arg(recipes_dir);
    for dir in &options.include_dirs {
        command.arg("-I").arg(dir);
    }
    for define in &options.defines {
        command.arg("-D").arg(define);
    }
    command
        .args(["-I", ENGINE_SHADERS_DIR])
        .args(["-entry", entry, "-stage", "compute", "-target", "spirv"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("lancement de slangc (installé ? dans le PATH ?)")
}

/// Attend `child` et rend sa sortie standard (le SPIR-V) et ses avertissements (vides
/// si aucun). Échec → erreur avec ses diagnostics.
fn finish(child: Child, recipe: &str) -> Result<(Vec<u8>, String)> {
    let output = child.wait_with_output().context("attente de slangc")?;
    let messages = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    if !output.status.success() {
        bail!("compilation de la recette `{recipe}` :\n{messages}");
    }
    Ok((output.stdout, messages))
}

/// `read_spv` vérifie l'en-tête SPIR-V et rend des mots de 32 bits.
fn read_spv(bytes: Vec<u8>, entry: &str) -> Result<Vec<u32>> {
    ash::util::read_spv(&mut std::io::Cursor::new(bytes))
        .with_context(|| format!("SPIR-V invalide en sortie de slangc ({entry})"))
}
